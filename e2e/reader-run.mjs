// Reader check: a headless browser (Firefox unless --browser says otherwise) loads the index.html of an exported
// single-file bundle (over http and from file://) and of a folder bundle (over
// http; from file:// it must say it is unsupported). Asserts widgets mount
// lazily (a figure below the fold stays its poster, with no frame and, in a
// folder, no request for its document, until scrolled to), every widget frame
// is mounted once inside the reflowed article, sandbox="allow-scripts" exactly,
// every widget reaches ready (its poster is then replaced), the poster is
// shown with scripts off, the article itself (title, headings, one contents
// nav, footnotes collected into a list, the pdf offered as a download and not
// embedded), the reader's meta CSP, no request beyond the
// bundle's own files, and the spike's controls: an unsandboxed and an
// allow-same-origin frame read their parent (red), a widget that navigates its
// own frame off-site is stopped by the reader's CSP but not by a copy of the
// page with the CSP removed (red).
//
//   node e2e/reader-run.mjs --single <file.html> --folder <dir> [--browser chromium|firefox|webkit]
//
// make test-papers exports the bundles (tests/papers.rs) and calls this with them. Needs a
// browser for playwright-core (npx playwright-core install firefox chromium webkit).
//
// With --embed-single, --embed-folder, --embed-ports A,B,U, --cert and --key it
// also runs the declared-origin cells over the html-origins paper:
// three https listeners on 127.0.0.1 (one self-signed certificate, which the
// browser context is told to accept) play fig-embed's widget.json origin (A),
// fig-macro's macro-option origin (B) and an origin nobody declared (U).
// Declared frames must load and render; U, and A framed by fig-macro, must
// not; fig-macro navigating its own frame to A must not either (the
// single-file reader's frame-src is the union, so a per-widget wrapper
// policy holds it). Copies of the bundles with each policy removed show
// which layer holds (red controls).
//
// With --video-single and --video-folder it plays fig-clip, a youtube@1
// widget, in each profile, the provider answered by a stub: nothing is
// requested before the click, and after it the page frames the player over
// the widget; it moves, closes, and refuses a provider the runtime does not
// declare.
import { existsSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { createServer } from 'node:http';
import { createServer as createHttpsServer } from 'node:https';
import { extname, join, normalize } from 'node:path';
import { pathToFileURL } from 'node:url';
import {
  arg,
  check,
  cspContext,
  engineName,
  finish,
  launch,
  manifestOf,
  sleep,
  until,
  violations,
} from './browser.mjs';

const singleFile = arg('--single');
const customProof = arg('--custom-proof');
const customProofBad = arg('--custom-proof-bad');
const kitSingle = arg('--kit-single');
const kitFolder = arg('--kit-folder');
const paramsSingle = arg('--params-single');
const paramsFolder = arg('--params-folder');
const extendsProof = arg('--extends-proof');
const videoSingle = arg('--video-single');
const videoFolder = arg('--video-folder');
const embedSingle = arg('--embed-single');
const embedFolder = arg('--embed-folder');
const embedPorts = arg('--embed-ports');
const folderDir = arg('--folder');
// Headless Firefox refuses WebGL on a software renderer (Mesa llvmpipe on a
// GPU-less CI runner), which leaves the model widget in error; force it on.
const browser = await launch(
  'e2e/reader-run.mjs --single <file.html> --folder <dir>',
  ['--single', '--folder'],
  engineName === 'firefox' ? { firefoxUserPrefs: { 'webgl.force-enabled': true } } : {},
);

const MIME = {
  '.html': 'text/html',
  '.json': 'application/json',
  '.pdf': 'application/pdf',
  '.png': 'image/png',
  '.jpg': 'image/jpeg',
  '.css': 'text/css',
};

// One static host per bundle, plus a listener that must never be reached.
// `nocsp` serves the same index.html with its reader CSP meta removed, and
// `hosted` with a host's head script that sets the colour mode to dark and
// a host's header before <main>; `inline` with paper.reader.contents set to
// inline in its manifest (the nav already sits after the abstract, where the
// exporter puts an inline list).
const leaks = [];
const leakServer = createServer((req, res) => {
  leaks.push(req.url);
  res.statusCode = 404;
  res.end();
});
await new Promise((r) => leakServer.listen(0, '127.0.0.1', r));
const leakOrigin = `http://127.0.0.1:${leakServer.address().port}`;

// A listener on 127.0.0.1 answering each path with handler(path), a
// { type, body } or null for a 404, and recording the paths asked for.
function serve(handler) {
  const requests = [];
  const server = createServer((req, res) => {
    const path = decodeURIComponent(new URL(req.url, 'http://x').pathname);
    requests.push(path);
    const r = handler(path);
    res.statusCode = r ? 200 : 404;
    if (r) res.setHeader('content-type', r.type);
    res.end(r?.body);
  });
  return new Promise((r) =>
    server.listen(0, '127.0.0.1', () =>
      r({ server, requests, origin: `http://127.0.0.1:${server.address().port}` }),
    ),
  );
}

// The file at `rel` under `root`, or null.
function fileIn(root, rel) {
  const p = join(root, normalize(rel));
  if (!p.startsWith(root) || !existsSync(p) || !statSync(p).isFile()) return null;
  return { type: MIME[extname(p)] ?? 'application/octet-stream', body: readFileSync(p) };
}

const pages = {
  '/': (html) => html,
  '/index.html': (html) => html,
  '/nocsp.html': (html) => html.replace(/<meta http-equiv="Content-Security-Policy"[^>]*>/, ''),
  '/inline.html': (html) => html.replace('"contents":"left"', '"contents":"inline"'),
  '/hosted.html': (html) =>
    html
      .replace(
        '</title>',
        `</title><script>document.documentElement.setAttribute('data-m-mode', 'dark')</script>`,
      )
      .replace(
        '<main>',
        '<header class="note host-chrome"><a href="/">Host</a><h1>Site</h1></header><main>',
      ),
};
const host = (root, indexFile) =>
  serve((rel) =>
    pages[rel]
      ? { type: 'text/html', body: pages[rel](readFileSync(indexFile, 'utf8')) }
      : fileIn(root, rel),
  );

const singleHtml = readFileSync(singleFile, 'utf8');
const manifest = manifestOf(singleHtml);
const ids = manifest.widgets.map((w) => w.id);
const folderManifest = JSON.parse(readFileSync(join(folderDir, 'manifest.json'), 'utf8'));
check(
  'both bundles list the same widgets in the same order',
  JSON.stringify(folderManifest.widgets.map((w) => w.id)) === JSON.stringify(ids) && ids.length > 0,
  ids.join(','),
);

const singleDir = join(singleFile, '..');
const single = await host(singleDir, singleFile);
const folder = await host(folderDir, join(folderDir, 'index.html'));

// Widgets mount lazily, as they come near the screen: scroll each figure
// into view in turn until it leaves `deferred`, then back to the top.
async function scrollThrough(page) {
  const figs = page.locator('figure[data-widget]');
  const n = await figs.count();
  for (let i = 0; i < n; i++) {
    const f = figs.nth(i);
    await f.scrollIntoViewIfNeeded();
    await until(async () => (await f.getAttribute('data-state')) !== 'deferred', 10_000);
  }
  await page.evaluate(() => window.scrollTo(0, 0));
}

// A page at `url` that records CSP violations, every widget brought near the screen.
async function opened(url, options = {}) {
  const ctx = await cspContext(browser, options);
  const page = await ctx.newPage();
  await page.goto(url);
  await scrollThrough(page);
  return { ctx, page };
}

// The page's state once every widget named in `ids` is live, else null.
const liveAll = (page, ids) =>
  until(async () => {
    const s = await inspect(page);
    const mine = s.order.map((id, i) => [id, s.frames[i]]).filter(([id]) => ids.includes(id));
    return mine.length === ids.length && mine.every(([, f]) => f.live) ? s : null;
  });

// The page's state once every widget is live or poster-only, else null.
const settledOrPoster = (page) =>
  until(async () => {
    const s = await inspect(page);
    return s.frames.length > 0 && s.frames.every((f) => f.live || f.state === 'poster-only')
      ? s
      : null;
  });

// A paper's single-file and folder exports, as [label, served root, index file].
const bothWays = (single, folder) => [
  ['single-file', join(single, '..'), single],
  ['folder', folder, join(folder, 'index.html')],
];

// The first frame of the page where `probe` holds.
async function frameOf(page, probe) {
  for (const f of page.frames()) {
    if (await f.evaluate(probe).catch(() => false)) return f;
  }
  return null;
}

// Where each widget figure sits against the screen at load, and whether it
// has mounted: a figure more than one and a half screens down is past the
// reader's look-ahead (half a screen) and must still be its poster.
const atLoad = (page) =>
  page.evaluate(() =>
    [...document.querySelectorAll('figure[data-widget]')].map((f) => {
      const r = f.getBoundingClientRect();
      return {
        id: f.dataset.widget,
        far: r.top > innerHeight * 2.0,
        inView: r.top < innerHeight * 0.9 && r.bottom > 0,
        state: f.dataset.state ?? '',
        frames: f.querySelectorAll('iframe').length,
        posterShown: getComputedStyle(f.querySelector('.poster')).display !== 'none',
      };
    }),
  );

// What a loaded reader looks like, read from its live DOM.
// A chart widget's hover tooltip (`#tip`): whether the page has one, whether
// hovering its marks shows it, and its text. Single-file nests the widget
// document inside a per-widget wrapper frame, so it scans every frame rather
// than the figure's own iframe.
async function chartTip(page) {
  let found = false;
  let shown = false;
  let text = '';
  for (const fr of page.frames()) {
    let has = false;
    try {
      has = (await fr.locator('#tip').count()) > 0;
    } catch {
      continue;
    }
    if (!has) continue;
    found = true;
    // The chart renders SVG marks (createView(..., 'svg')); Vega only
    // tooltips over actual marks, so sweep a grid across the svg rather
    // than hovering its possibly-empty centre.
    try {
      const svg = fr.locator('#chart svg');
      const bb = await svg.boundingBox();
      if (bb) {
        for (const fx of [0.2, 0.4, 0.5, 0.6, 0.8]) {
          for (const fy of [0.25, 0.4, 0.55, 0.7]) {
            await svg.hover({
              position: { x: Math.floor(bb.width * fx), y: Math.floor(bb.height * fy) },
              timeout: 5000,
            });
            await page.waitForTimeout(250);
            text = (await fr.locator('#tip').textContent()) ?? '';
            shown = !(await fr.locator('#tip[hidden]').count()) && text.trim().length > 0;
            if (shown) break;
          }
          if (shown) break;
        }
      }
    } catch {
      /* detached mid-hover; shown stays false with the evidence below */
    }
    break;
  }
  return { found, shown, text };
}

const inspect = (page) =>
  page.evaluate(() => {
    const figs = [...document.querySelectorAll('figure[data-widget]')];
    // Resolve the plate token through a dummy so hex and rgb compare equal.
    const dummy = document.createElement('div');
    dummy.style.background = 'var(--m-figure-bg)';
    document.body.append(dummy);
    const plateToken = getComputedStyle(dummy).backgroundColor;
    dummy.remove();
    return {
      order: figs.map((f) => f.dataset.widget),
      plateToken,
      frames: figs.map((f) => {
        const fr = f.querySelectorAll('iframe');
        return {
          count: fr.length,
          sandbox: fr[0]?.getAttribute('sandbox'),
          live: f.classList.contains('live'),
          state: f.dataset.state ?? '',
          posterShown: getComputedStyle(f.querySelector('.poster')).display !== 'none',
          caption:
            (
              f.querySelector('figcaption') ??
              f.parentElement?.closest('figure')?.querySelector(':scope > figcaption')
            )?.textContent ?? '',
          alt: f.querySelector('.poster')?.getAttribute('alt') ?? '',
          note: f.querySelector('.m-widget-note')?.textContent?.trim() ?? '',
          plate: (() => {
            // The plate is the .frame box inside the figure, not the
            // figure itself (which stays transparent).
            const bg = getComputedStyle(f.querySelector('.frame') ?? f).backgroundColor;
            const alpha = bg.startsWith('rgba') ? Number(bg.split(',').pop().replace(')', '')) : 1;
            return { bg, opaque: alpha === 1 };
          })(),
          mounted: !!(fr[0] && (fr[0].srcdoc || fr[0].getAttribute('src'))),
        };
      }),
      pdfLink: document.getElementById('pdf-link')?.getAttribute('href')?.slice(0, 30),
      pdfEmbedded: !!document.querySelector('object, embed, #pdf'),
      title: document.querySelector('article h1')?.textContent?.trim() ?? '',
      headings: [...document.querySelectorAll('article h2.ltx_title')].length,
      navCount: document.querySelectorAll('nav.m-contents').length,
      tocCount: document.querySelectorAll('.m-toc').length,
      navLinks: [...document.querySelectorAll('nav.m-contents a')].map((a) => ({
        ok: !!document.getElementById(a.getAttribute('href').slice(1)),
        text: a.textContent.trim(),
      })),
      navInArticleBeforeFigures: (() => {
        const n = document.querySelector('article nav.m-contents');
        const f = document.querySelector('figure[data-widget]');
        return !n || !f || !!(n.compareDocumentPosition(f) & Node.DOCUMENT_POSITION_FOLLOWING);
      })(),
      notesListed: document.querySelectorAll('.m-notes li').length,
      notesInline: document.querySelectorAll('.ltx_note.ltx_role_footnote').length,
      posters: figs.map((f) => {
        const i = f.querySelector('.poster');
        const r = i.getBoundingClientRect();
        const fr = f.querySelector('.frame').getBoundingClientRect();
        return {
          fit: getComputedStyle(i).objectFit,
          ar: f.style.getPropertyValue('--ar').trim(),
          framed: Math.abs(r.width - fr.width) < 2 && Math.abs(r.height - fr.height) < 2,
        };
      }),
      csp: document.querySelector('meta[http-equiv="Content-Security-Policy"]')?.content,
      title: document.title,
      unsupported: document.querySelector('.unsupported')?.textContent ?? '',
      anyUnsafeFrame: [...document.querySelectorAll('iframe')].some((f) =>
        (f.getAttribute('sandbox') ?? '').includes('allow-same-origin'),
      ),
    };
  });

async function reader(label, url, expectCsp, requests = null) {
  const ctx = await cspContext(browser, { viewport: { width: 900, height: 700 } });
  const page = await ctx.newPage();
  await page.goto(url);
  // Lazy mount: give a wrong eager mount time to happen first.
  await page.waitForTimeout(1500);
  const lazy = await atLoad(page);
  const far = lazy.filter((f) => f.far);
  check(
    `${label}: widgets below the fold stay posters, with no frame, until scrolled to`,
    far.length > 0 && far.every((f) => f.state === 'deferred' && f.frames === 0 && f.posterShown),
    JSON.stringify(lazy),
  );
  const inView = lazy.filter((f) => f.inView);
  check(
    `${label}: a widget on screen at load mounts without a scroll`,
    inView.every((f) => f.state !== 'deferred' && f.frames === 1),
    JSON.stringify(inView),
  );
  if (requests) {
    const early = far.filter((f) => requests.includes(`/widgets/${f.id}/index.html`));
    check(
      `${label}: an off-screen widget's document is not requested until it mounts`,
      early.length === 0,
      JSON.stringify(early.map((f) => f.id)),
    );
  }
  await scrollThrough(page);
  const all = await until(async () => {
    const s = await inspect(page);
    return s.frames.length && s.frames.every((f) => f.live || f.state === 'error') ? s : null;
  });
  const s = all ?? (await inspect(page));
  check(
    `${label}: every widget frame is mounted once, in the article`,
    JSON.stringify([...s.order].sort()) === JSON.stringify([...ids].sort()) &&
      s.frames.every((f) => f.count === 1 && f.mounted),
    JSON.stringify(s.order),
  );
  check(
    `${label}: every frame is sandbox="allow-scripts" exactly`,
    s.frames.every((f) => f.sandbox === 'allow-scripts') && !s.anyUnsafeFrame,
    JSON.stringify(s.frames.map((f) => f.sandbox)),
  );
  check(
    `${label}: every widget reaches ready and its poster is replaced`,
    s.frames.every((f) => f.live && !f.posterShown),
    JSON.stringify(s.frames.map((f) => [f.live, f.state, f.posterShown])),
  );
  check(
    `${label}: no widget ends in an error status`,
    s.frames.filter((f) => f.state === 'error').length === 0,
    JSON.stringify(s.frames.map((f) => f.state)),
  );
  check(
    `${label}: the pdf is offered as a download and not embedded`,
    !!s.pdfLink && !s.pdfEmbedded,
    JSON.stringify([s.pdfLink, s.pdfEmbedded]),
  );
  check(
    `${label}: the article has its title and section headings`,
    !!s.title && s.headings > 0,
    JSON.stringify([s.title, s.headings]),
  );
  // One section or none means the exporter deliberately omits the list
  // (pinned by the article unit tests); more than one is the
  // duplicate-contents bug. When present it is the article's own.
  check(
    `${label}: at most one contents list, the article's own, linking to real sections`,
    s.navCount <= 1 &&
      s.tocCount === 0 &&
      (s.navCount === 0 ||
        (s.navLinks.length > 0 && s.navLinks.every((l) => l.ok) && s.navInArticleBeforeFigures)),
    JSON.stringify([s.navCount, s.tocCount, s.navLinks.filter((l) => !l.ok)]),
  );
  check(
    `${label}: footnotes are collected into one list`,
    s.notesInline === 0 || s.notesListed === s.notesInline,
    JSON.stringify([s.notesListed, s.notesInline]),
  );
  check(
    `${label}: each poster fills its frame, contained, at the widget's aspect ratio`,
    s.posters.every((p) => p.fit === 'contain' && /^[\d.]+ \/ [\d.]+$/.test(p.ar)),
    JSON.stringify(s.posters),
  );
  check(
    `${label}: each widget's poster carries its alt text, which no caption repeats`,
    s.frames.every((f) => f.alt.trim().length > 0 && !f.caption.includes(f.alt)),
    JSON.stringify(s.frames.map((f) => [f.alt, f.caption])),
  );
  check(
    `${label}: every widget frame sits on the opaque figure plate`,
    s.frames.length > 0 &&
      s.plateToken !== 'rgba(0, 0, 0, 0)' &&
      s.frames.every((f) => f.plate.opaque),
    JSON.stringify([s.plateToken, s.frames.map((f) => f.plate.bg)]),
  );
  // Chart hover tooltip: only pages with a chart widget have one to hover
  // (the embed variant has none, so absence there is a skip, not a pass).
  {
    const { found, shown, text } = await chartTip(page);
    check(
      `${label}: chart hover shows its tooltip`,
      found && shown,
      found ? JSON.stringify(text.slice(0, 120)) : 'no chart widget on this page',
    );
  }
  // Plotly hover: its own hover label, drawn into the plot's hover layer.
  {
    let found = false;
    let text = '';
    for (const fr of page.frames()) {
      let has = false;
      try {
        has = (await fr.locator('#plot .main-svg').count()) > 0;
      } catch {
        continue;
      }
      if (!has) continue;
      found = true;
      try {
        const plot = fr.locator('#plot .nsewdrag').first();
        const bb = await plot.boundingBox();
        if (bb) {
          for (const fx of [0.15, 0.4, 0.6, 0.85]) {
            await plot.hover({
              position: { x: Math.floor(bb.width * fx), y: Math.floor(bb.height * 0.5) },
              timeout: 5000,
            });
            await page.waitForTimeout(250);
            text = (await fr.locator('#plot .hoverlayer .hovertext').allTextContents()).join(' ');
            if (text.trim()) break;
          }
        }
      } catch {
        /* detached mid-hover; text stays empty with the evidence below */
      }
      break;
    }
    check(
      `${label}: plotly hover shows its label`,
      found && text.trim().length > 0,
      found ? JSON.stringify(text.slice(0, 120)) : 'no plotly widget on this page',
    );
  }
  check(`${label}: the reader's meta CSP is the exporter's`, s.csp === expectCsp, s.csp);
  const broken = await violations(page);
  check(
    `${label}: the reader's own page breaks no CSP directive`,
    broken.length === 0,
    broken.join('; '),
  );
  return { ctx, page, s };
}

const fold = readFileSync(new URL('../src-tauri/core/src/bundle/fold.rs', import.meta.url), 'utf8');
const constant = (name) => new RegExp(`const ${name}: &str = "([^"]*)";`).exec(fold)[1];
const SINGLE_CSP = constant('SINGLE_FILE_READER_POLICY');
// The fixture's chart@1 and table@1 run on the kit: a folder mounts kit
// widgets as srcdoc, so its reader policy carries their media.
const FOLDER_CSP = constant('FOLDER_READER_POLICY').replace(
  'font-src',
  'media-src data: blob:; font-src',
);

// ---- the three loads ----
const sH = await reader('single-file over http', `${single.origin}/`, SINGLE_CSP);
check(
  'single-file over http: the pdf link is the inline data url',
  sH.s.pdfLink.startsWith('data:application/pdf'),
  sH.s.pdfLink,
);
check(
  'single-file over http: the page is one request (plus a favicon)',
  single.requests.filter((p) => p !== '/favicon.ico').length === 1,
  single.requests.join(','),
);
await sH.ctx.close();

const sF = await reader('single-file from file://', pathToFileURL(singleFile).href, SINGLE_CSP);
await sF.ctx.close();

const fH = await reader('folder over http', `${folder.origin}/`, FOLDER_CSP, folder.requests);
check(
  'folder over http: the pdf link points at paper.pdf',
  fH.s.pdfLink === 'paper.pdf',
  JSON.stringify(fH.s),
);
check(
  'folder over http: only bundle files were requested',
  folder.requests.every(
    (p) => p === '/' || p === '/favicon.ico' || /^\/(assets|widgets|figures|kit)\//.test(p),
  ),
  folder.requests.join(','),
);
await fH.ctx.close();

// ---- a host page that sets the colour mode itself ----
// The host's head script sets data-m-mode before the reader starts: the
// page follows it, the reader's own toggle is hidden, nothing is stored,
// and a later change to the attribute repaints the page.
{
  const ctx = await browser.newContext({ colorScheme: 'light' });
  const page = await ctx.newPage();
  await page.goto(`${folder.origin}/hosted.html`);
  const state = () =>
    page.evaluate(() => ({
      theme: document.body.getAttribute('data-theme'),
      toggle: document.querySelector('.m-mode')?.hidden,
      stored: localStorage.getItem('mfw-reader-mode'),
    }));
  const first = await until(async () => {
    const s = await state();
    return s.theme ? s : null;
  }, 10_000);
  check(
    'hosted: the host-set dark mode wins over a light system, with the toggle hidden',
    first?.theme === 'dark' && first.toggle === true && first.stored === null,
    JSON.stringify(first),
  );
  const chrome = await page.evaluate(() => {
    const css = (el) => getComputedStyle(el);
    const host = document.querySelector('.host-chrome');
    const own = document.querySelector('main article a, main a');
    return {
      maxWidth: css(host).maxWidth,
      hostLink: css(host.querySelector('a')).color,
      readerLink: own && css(own).color,
      // The reader sets its h1 margin to 0; the host's keeps the browser's.
      hostH1Margin: css(host.querySelector('h1')).marginTop,
    };
  });
  check(
    "hosted: the reader's rules leave the host's header beside main alone",
    chrome.maxWidth === 'none' &&
      chrome.hostLink !== chrome.readerLink &&
      chrome.hostH1Margin !== '0px',
    JSON.stringify(chrome),
  );
  // The host sizes main with a plain rule, and the paper lays itself out in
  // main's width, not the window's (1280px here).
  const layout = () =>
    page.evaluate(() => ({
      grid: getComputedStyle(document.querySelector('main article')).display === 'grid',
      open: (document.querySelector('.m-contents ol')?.getBoundingClientRect().height ?? 0) > 0,
    }));
  const hostWidth = (rule) =>
    page.evaluate((rule) => {
      let s = document.getElementById('host-width');
      if (!s) {
        s = document.createElement('style');
        s.id = 'host-width';
        document.body.append(s);
      }
      s.textContent = rule;
    }, rule);
  await hostWidth('main { max-width: 30rem }');
  const narrow = await until(async () => {
    const l = await layout();
    return !l.grid && l.open ? l : null;
  }, 5000);
  check(
    'hosted: in a narrow host main the contents sit in the text, open',
    !!narrow,
    JSON.stringify(await layout()),
  );
  await hostWidth('main { max-width: 80rem }');
  const roomy = await until(async () => {
    const l = await layout();
    return l.grid && l.open ? l : null;
  }, 5000);
  check(
    'hosted: widening main puts the contents beside the text again',
    !!roomy,
    JSON.stringify(await layout()),
  );
  await page.evaluate(() => document.documentElement.setAttribute('data-m-mode', 'light'));
  const light = await until(async () => {
    const s = await state();
    return s.theme === 'light' ? s : null;
  }, 5000);
  check(
    'hosted: the page follows the host changing the attribute, storing nothing',
    light?.stored === null,
    JSON.stringify(light ?? (await state())),
  );
  await ctx.close();
}

// ---- a paper whose contents sit in the text ----
// paper.reader.contents inline keeps the list in the text, open, even where
// main has room to put it beside the text.
{
  const ctx = await browser.newContext({ viewport: { width: 1400, height: 900 } });
  const page = await ctx.newPage();
  await page.goto(`${folder.origin}/inline.html`);
  const layout = () =>
    page.evaluate(() => {
      const nav = document.querySelector('.m-contents');
      return {
        manifest: JSON.parse(document.getElementById('mfw-manifest').textContent).paper.reader
          .contents,
        grid: getComputedStyle(document.querySelector('main article')).display === 'grid',
        open: (nav?.querySelector('ol')?.getBoundingClientRect().height ?? 0) > 0,
        toggle: !!nav?.querySelector('button'),
        above:
          !!nav &&
          nav.getBoundingClientRect().bottom <=
            document.querySelector('main section').getBoundingClientRect().top,
      };
    });
  const inline = await until(async () => {
    const l = await layout();
    return l.open ? l : null;
  }, 10_000);
  check(
    'contents inline: in a wide window the list stays in the text, open, with no toggle',
    inline?.manifest === 'inline' && !inline.grid && !inline.toggle && inline.above,
    JSON.stringify(inline ?? (await layout())),
  );
  await ctx.close();
}

const fF = await browser.newContext();
const fFP = await fF.newPage();
await fFP.goto(pathToFileURL(join(folderDir, 'index.html')).href);
const fFs = await until(async () => {
  const s = await inspect(fFP);
  return s.unsupported ? s : null;
}, 5000);
check(
  'folder from file://: the page says it is unsupported and shows no frame',
  !!fFs && /http/.test(fFs.unsupported) && (await fFP.locator('iframe').count()) === 0,
  fFs?.unsupported,
);
await fF.close();

// ---- the model and the chart under input ----
// The model's snapshot (asked for over the bridge, as the poster renderer
// does) follows the reader into dark mode and changes as a drag orbits its
// camera. A sibling frame posting a forged init and a magenta theme to every
// frame reaches none of them. Hovering the chart's bar fires its mouseover
// param (a red stroke) and shows the tooltip; leaving hides it.
{
  const { ctx, page } = await opened(`${single.origin}/`, {
    colorScheme: 'light',
    viewport: { width: 900, height: 900 },
  });
  check(
    'input: the model and the chart reach live',
    !!(await liveAll(page, ['fig-mesh', 'fig-chart'])),
  );
  const mesh = page.locator('figure[data-widget="fig-mesh"]');
  await mesh.scrollIntoViewIfNeeded();
  const snap = async () => {
    const png = await page.evaluate(
      (id) =>
        new Promise((done) => {
          const win = document.querySelector(`figure[data-widget="${id}"] iframe`).contentWindow;
          const requestId = `r${Math.random()}`;
          addEventListener('message', (e) => {
            if (e.source === win && e.data?.requestId === requestId) done(e.data.png);
          });
          win.postMessage({ mfw: 1, type: 'snapshot-request', requestId }, '*');
          setTimeout(() => done(null), 5000);
        }),
      'fig-mesh',
    );
    const look = await page.evaluate(async (src) => {
      if (!src) return null;
      const img = new Image();
      img.src = src;
      await img.decode();
      const c = Object.assign(document.createElement('canvas'), {
        width: img.width,
        height: img.height,
      });
      const g = c.getContext('2d');
      g.drawImage(img, 0, 0);
      const d = g.getImageData(0, 0, c.width, c.height).data;
      let magenta = 0;
      for (let i = 0; i < d.length; i += 4) {
        if (d[i] > 240 && d[i + 1] < 20 && d[i + 2] > 240) magenta++;
      }
      return { corner: [d[0], d[1], d[2]], magenta };
    }, png);
    return { png, ...look };
  };
  const light = await snap();
  for (let i = 0; i < 3 && (await page.getAttribute('body', 'data-theme')) !== 'dark'; i++) {
    await page.click('.m-mode');
  }
  await sleep(500);
  const dark = await snap();
  check(
    'input: dark mode changes the model background',
    light.corner?.every((v) => v > 200) && dark.corner?.[0] < 60 && dark.corner?.[2] < 60,
    JSON.stringify([light.corner, dark.corner]),
  );
  const box = await mesh.locator('iframe').boundingBox();
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width / 2 + 100, box.y + box.height / 2 + 40, { steps: 8 });
  await page.mouse.up();
  await sleep(300);
  const turned = await snap();
  check('input: dragging orbits the model camera', !!turned.png && turned.png !== dark.png);
  const reached = await page.evaluate(
    () =>
      new Promise((done) => {
        addEventListener('message', (e) => {
          if (e.data?.forged >= 0) done(e.data.forged);
        });
        const f = document.createElement('iframe');
        f.setAttribute('sandbox', 'allow-scripts');
        f.srcdoc =
          `<script>
var n = 0, b = new ArrayBuffer(8), bg = { '--m-figure-bg': '#ff00ff' };
(function all(w) {
  for (var i = 0; i < w.frames.length; i++) {
    var t = w.frames[i];
    if (t === window) continue;
    t.postMessage({ mfw: 1, type: 'init', protocol: 1, widgetId: 'forged', runtime: 'x@1', alt: 'forged',
      options: {}, theme: { mode: 'dark', tokens: bg }, sources: { model: { name: 'x', mime: '', sha256: '', bytes: b } } }, '*');
    t.postMessage({ mfw: 1, type: 'theme', mode: 'dark', tokens: bg }, '*');
    n++;
    all(t);
  }
})(parent);
parent.postMessage({ forged: n }, '*');
<` + '/script>';
        document.body.append(f);
        setTimeout(() => done(-1), 5000);
      }),
  );
  await sleep(800);
  const after = await snap();
  const targets = page.frames().length - 2;
  check(
    "input: a sibling's forged init and theme reach every frame and change nothing",
    targets >= 2 &&
      reached === targets &&
      (await mesh.getAttribute('data-state')) === 'ready' &&
      after.magenta === 0 &&
      JSON.stringify(after.corner) === JSON.stringify(turned.corner),
    JSON.stringify([
      reached,
      targets,
      await mesh.getAttribute('data-state'),
      after.magenta,
      after.corner,
    ]),
  );
  const chart = await frameOf(page, () => !!document.querySelector('#chart svg'));
  const bar = chart.locator('.mark-rect path').first();
  await page.locator('figure[data-widget="fig-chart"]').scrollIntoViewIfNeeded();
  await sleep(300);
  const bb = await bar.boundingBox();
  const tip = () => chart.locator('#tip').evaluate((t) => (t.hidden ? null : t.textContent));
  await page.mouse.move(2, 2);
  const before = await until(async () => (await tip()) === null, 3000);
  await page.mouse.move(bb.x + bb.width / 2, bb.y + bb.height / 2, { steps: 4 });
  const stroke = () => bar.getAttribute('stroke');
  check(
    'input: hovering the bar fires its mouseover param with the SVG renderer',
    (await until(async () => (await stroke()) === '#cc0000', 5000)) === true,
    String(await stroke()),
  );
  const shown = await until(tip, 5000);
  await page.mouse.move(2, 2, { steps: 4 });
  check(
    'input: the chart tooltip shows only while the pointer is over a bar',
    before === true && !!shown && (await until(async () => (await tip()) === null, 5000)) === true,
    JSON.stringify([before, shown, await tip()]),
  );
  await ctx.close();
}

// ---- custom runtimes: one live widget, one fallback poster ----
// --custom-proof points at the runtime paper's single-file bundle
// (tests/papers.rs exports it): heatmap@1 approved and live, stl-viewer@1
// missing and poster-only.
if (customProof) {
  const proofManifest = manifestOf(readFileSync(customProof, 'utf8'));
  check(
    'custom proof: the manifest carries the approved runtime entry, flagged a package',
    !!proofManifest.runtimes?.['heatmap@1']?.digest &&
      proofManifest.runtimes['heatmap@1'].license === 'MIT-0' &&
      proofManifest.runtimes['heatmap@1'].builtin === false,
    Object.keys(proofManifest.runtimes ?? {}).join(','),
  );
  check(
    'custom proof: format 2 lists the built-ins it runs, flagged built-in',
    proofManifest.formatVersion === 2 &&
      proofManifest.widgets
        .filter((w) => w.type !== 'custom')
        .every((w) => proofManifest.runtimes?.[w.runtime]?.builtin === true),
    JSON.stringify(proofManifest.runtimes ?? {}).slice(0, 300),
  );
  const proof = await host(join(customProof, '..'), customProof);
  const { ctx, page } = await opened(`${proof.origin}/`);
  const heatW = proofManifest.widgets.find((w) => w.runtime === 'heatmap@1') ?? {};
  const stlW = proofManifest.widgets.find((w) => w.runtime === 'stl-viewer@1') ?? {};
  const heatId = heatW.id;
  const stlId = stlW.id;
  check(
    'custom proof: the manifest names the live and the missing runtimes',
    !!heatId && !!stlId,
    proofManifest.widgets.map((w) => `${w.id}:${w.runtime ?? w.type}`).join(','),
  );
  const c = await settledOrPoster(page);
  check('custom proof: the page settles with every widget live or poster-only', !!c);
  const st = await page.evaluate(
    ([h, s]) => {
      const fig = (id) => document.querySelector(`figure[data-widget="${id}"]`);
      const heat = fig(h);
      const stl = fig(s);
      return {
        heatLive: heat?.classList.contains('live') ?? null,
        heatSandbox: heat?.querySelector(':scope iframe')?.getAttribute('sandbox') ?? null,
        heatPosterShown:
          heat == null ? null : getComputedStyle(heat.querySelector('.poster')).display !== 'none',
        stlState: stl?.dataset.state ?? null,
        stlNote: stl?.querySelector('.m-widget-note')?.textContent?.trim() ?? null,
      };
    },
    [heatId, stlId],
  );
  check(
    'custom proof: the approved runtime mounts live, sandboxed exactly allow-scripts',
    st.heatLive === true && st.heatSandbox === 'allow-scripts' && st.heatPosterShown === false,
    JSON.stringify(st),
  );
  check(
    'custom proof: the missing runtime stays poster-only with its note',
    st.stlState === 'poster-only' &&
      (stlW.runtime == null ||
        (st.stlNote?.includes(stlW.runtime) && st.stlNote?.includes('not installed'))),
    JSON.stringify(st),
  );
  check(
    'custom proof: the reader CSP is the single-file policy with no violations',
    c?.csp === SINGLE_CSP && (await violations(page)).length === 0,
    JSON.stringify([c?.csp?.slice(0, 60), await violations(page)]),
  );
  await ctx.close();
}

// ---- kit delivery: modules spliced into each widget at mount ----
// --kit-single and --kit-folder point at the kit paper exported
// both ways (tests/papers.rs): two custom widgets whose runtimes list kit
// modules (controls and axes; axes and tooltip), where axes reads scales,
// and the built-ins on theirs (table@1 on table, model@1 on scene3d,
// video@1 on layout). The bundle stores each module of the kit this build
// embeds once (embed-runtime/built/kit's bytes); at mount the reader
// splices each widget's modules, dependencies first, as inline classic
// scripts ahead of the widget's own, in the folder too (which then mounts
// from a fetched document), with no CSP violation, and axes draws ticks
// through the scales spliced before it.
const kitExpected = {
  'fig-chart': ['controls', 'scales', 'axes'],
  'fig-demo': ['scales', 'axes', 'tooltip'],
  'tab-results': ['table'],
  'fig-mesh': ['scene3d'],
  'fig-clip': ['layout'],
};
const kitModules = ['axes', 'controls', 'layout', 'scales', 'scene3d', 'table', 'tooltip'];
const builtKit = new URL('../embed-runtime/built/kit/', import.meta.url);
if (kitSingle && kitFolder) {
  const [proof, single, folder] = ['kit', kitSingle, kitFolder];
  const html = readFileSync(single, 'utf8');
  const island = JSON.parse(
    /<script type="application\/json" id="mfw-kit">(.*?)<\/script>/s.exec(html)?.[1] ?? '{}',
  );
  const once = kitModules.map((n) => {
    const src = readFileSync(new URL(`${n}.js`, builtKit), 'utf8');
    const stored = readFileSync(join(folder, 'kit', `${n}.js`), 'utf8');
    return [n, island[n] === src, html.split(`this.mkit.${n}=`).length - 1, stored === src];
  });
  check(
    `${proof}: the single file holds each built module once`,
    Object.keys(island).sort().join() === kitModules.join() &&
      once.every(([, same, count]) => same && count === 1),
    JSON.stringify(once),
  );
  check(
    `${proof}: the folder stores each built module as its own file`,
    once.every(([, , , same]) => same),
    JSON.stringify(once),
  );
  for (const [label, root, file] of bothWays(single, folder)) {
    const kit = await host(root, file);
    const { ctx, page } = await opened(`${kit.origin}/`);
    const settled = await liveAll(page, Object.keys(kitExpected));
    check(
      `${proof} ${label}: every kit widget reaches live`,
      !!settled,
      JSON.stringify(settled?.frames),
    );
    // The widget's own document is the innermost frame: it holds its modules.
    const spliced = [];
    for (const f of page.frames()) {
      const got = await f
        .evaluate(() => {
          if (typeof mkit === 'undefined') return null;
          let ticks = null;
          if (mkit.axes?.axisTicks && mkit.scales?.linear) {
            try {
              const scale = mkit.scales.linear({ domain: [0, 10], range: [0, 100] });
              ticks = mkit.axes.axisTicks(scale, 3).map((t) => t.text);
            } catch (e) {
              ticks = String(e);
            }
          }
          return {
            mkit: Object.keys(mkit),
            exports: Object.fromEntries(
              Object.entries(mkit).map(([k, v]) => [k, Object.keys(v).length]),
            ),
            ticks,
            scripts: [...document.scripts].map((x) => x.textContent.slice(0, 30)),
          };
        })
        .catch(() => null);
      if (got) spliced.push(got);
    }
    const names = spliced.map((g) => g.mkit.join(',')).sort();
    check(
      `${proof} ${label}: each widget runs its modules in dependency order`,
      JSON.stringify(names) ===
        JSON.stringify(
          Object.values(kitExpected)
            .map((m) => m.join(','))
            .sort(),
        ),
      JSON.stringify(names),
    );
    check(
      `${proof} ${label}: every spliced module exports its api`,
      spliced.every((g) => Object.values(g.exports).every((n) => n > 0)),
      JSON.stringify(spliced.map((g) => g.exports)),
    );
    check(
      `${proof} ${label}: axes draws ticks through the spliced scales`,
      spliced.every(
        (g) => !g.mkit.includes('axes') || (Array.isArray(g.ticks) && g.ticks.length > 1),
      ),
      JSON.stringify(spliced.map((g) => g.ticks)),
    );
    check(
      `${proof} ${label}: the modules come before the widget's own scripts`,
      spliced.every((g) => g.scripts.slice(0, g.mkit.length).every((t) => t.includes('this.mkit'))),
      JSON.stringify(spliced.map((g) => g.scripts)),
    );
    const csp = await violations(page);
    check(`${proof} ${label}: no CSP violation`, csp.length === 0, JSON.stringify(csp));
    if (label === 'folder') {
      const kitRequests = kit.requests.filter((r) => r.startsWith('/kit/'));
      check(
        `${proof} folder: only the modules the widgets list are fetched`,
        [...new Set(kitRequests)].sort().join() === kitModules.map((n) => `/kit/${n}.js`).join(),
        kitRequests.join(','),
      );
    }
    await ctx.close();
    kit.server.close();
  }
}

// ---- widget-owned params: one widget's slider drives another ----
// --params-single and --params-folder are the params paper exported both
// ways (tests/papers.rs): fig-demo runs series@1 and takes over the paper's `cursor` (default 2, shown in
// the text) with its own param `at`; fig-chart, a chart@1 whose spec draws
// a rule at its `at`, follows it. Moving the series slider moves the
// chart's rule and the text; the chart's own frame cannot set the param.
if (paramsSingle && paramsFolder) {
  for (const [label, root, file] of bothWays(paramsSingle, paramsFolder)) {
    const site = await host(root, file);
    const { ctx, page } = await opened(`${site.origin}/`);
    const settled = await liveAll(page, ['fig-demo', 'fig-chart']);
    check(`params ${label}: the series and the chart reach live`, !!settled);
    const series = await frameOf(page, () => document.documentElement.dataset.at !== undefined);
    const chart = await frameOf(page, () => !!document.querySelector('.mark-rule.role-mark line'));
    check(`params ${label}: both widget frames found`, !!series && !!chart);
    if (series && chart) {
      const rule = () =>
        chart.evaluate(() => {
          const l = document.querySelector('.mark-rule.role-mark line');
          const g = l?.closest('g[transform]');
          return `${l?.getAttribute('transform') ?? ''}|${g?.getAttribute('transform') ?? ''}|${l?.getAttribute('x1') ?? ''}`;
        });
      const at0 = await series.evaluate(() => document.documentElement.dataset.at);
      const disabled = await series.evaluate(
        () => document.querySelector('input[type=range]').disabled,
      );
      const text = () =>
        page.evaluate(() => document.querySelector('.m-docparam-cursor')?.textContent);
      const text0 = await text();
      check(
        `params ${label}: the owner and the text start at the paper's default`,
        at0 === '2' && !disabled && text0 === '2',
        `${at0} ${disabled} ${text0}`,
      );
      const before = await rule();
      await series.evaluate(() => {
        const input = document.querySelector('input[type=range]');
        input.value = '3';
        input.dispatchEvent(new Event('input', { bubbles: true }));
      });
      const after = await until(async () => {
        const r = await rule();
        return r !== before ? r : null;
      });
      const text1 = await until(async () => ((await text()) === '3' ? '3' : null));
      check(
        `params ${label}: the text follows the series slider`,
        text1 === '3',
        String(await text()),
      );
      check(
        `params ${label}: moving the series slider moves the chart's rule`,
        !!after,
        `${before} -> ${after}`,
      );
      // A follower cannot write: the reader drops a param-set from the chart.
      await chart.evaluate(() =>
        parent.postMessage({ mfw: 1, type: 'param-set', name: 'at', value: 1 }, '*'),
      );
      await new Promise((r) => setTimeout(r, 300));
      const at1 = await series.evaluate(() => document.documentElement.dataset.at);
      check(`params ${label}: the follower cannot set the param`, at1 === '3', String(at1));
    }
    const csp = await violations(page);
    check(`params ${label}: no CSP violation`, csp.length === 0, JSON.stringify(csp));
    await ctx.close();
    site.server.close();
  }
}

// ---- shared selections: a brush in one widget highlights another ----
// The params paper again: fig-demo's series@1 kit brush sets the interval
// selection `window` (its local `span`); fig-brush, a chart@1 whose spec colours the
// points inside its plain param `brush`, binds the same selection. Dragging
// across the series highlights the chart's points inside the range; a
// click clears it.
if (paramsSingle && paramsFolder) {
  const HOT = '#d62a2a';
  for (const [label, root, file] of bothWays(paramsSingle, paramsFolder)) {
    const site = await host(root, file);
    // Tall enough that the series is wholly on screen to drag across.
    const { ctx, page } = await opened(`${site.origin}/`, {
      viewport: { width: 1280, height: 1200 },
    });
    const settled = await liveAll(page, ['fig-demo', 'fig-brush']);
    check(`selections ${label}: the series and the chart reach live`, !!settled);
    const series = await frameOf(page, () => !!document.querySelector('.mkit-brush'));
    const chart = await frameOf(
      page,
      () => !!document.querySelector('.mark-symbol.role-mark path'),
    );
    check(`selections ${label}: the brush and the chart frames found`, !!series && !!chart);
    if (series && chart) {
      const hot = () =>
        chart.evaluate(
          (c) =>
            [...document.querySelectorAll('.mark-symbol.role-mark path')].filter(
              (p) => (p.getAttribute('fill') ?? '').toLowerCase() === c,
            ).length,
          HOT,
        );
      check(`selections ${label}: nothing is highlighted at first`, (await hot()) === 0);
      await page.evaluate(() =>
        document
          .querySelector('figure[data-widget="fig-demo"]')
          .scrollIntoView({ block: 'center' }),
      );
      await new Promise((r) => setTimeout(r, 300));
      const box = await series.locator('.mkit-brush').boundingBox();
      // From 45% of the way across to the right edge: points 2, 3 and 4.
      const y = box.y + box.height / 2;
      await page.mouse.move(box.x + box.width * 0.45, y);
      await page.mouse.down();
      await page.mouse.move(box.x + box.width * 0.7, y, { steps: 4 });
      await page.mouse.move(box.x + box.width - 2, y, { steps: 4 });
      await page.mouse.up();
      const lit = await until(async () => ((await hot()) === 3 ? 3 : null));
      check(
        `selections ${label}: brushing the series highlights the chart's points inside it`,
        lit === 3,
        `${await hot()} highlighted; span ${await series.evaluate(() => document.documentElement.dataset.span)}`,
      );
      // The page may scroll while the frames resize: measure again.
      const again = await series.locator('.mkit-brush').boundingBox();
      await page.mouse.click(again.x + again.width * 0.2, again.y + again.height / 2);
      const cleared = await until(async () => ((await hot()) === 0 ? true : null));
      check(
        `selections ${label}: a click clears it in both`,
        cleared === true,
        String(await hot()),
      );
    }
    const csp = await violations(page);
    check(`selections ${label}: no CSP violation`, csp.length === 0, JSON.stringify(csp));
    await ctx.close();
    site.server.close();
  }
}

// ---- video: a runtime asks the page to frame its player ----
// --video-single and --video-folder are the video paper exported both ways
// (tests/papers.rs): fig-clip runs youtube@1. The provider is a
// stub that records each request; its page marks itself so the cell can see
// it ran in the frame the page made.
if (videoSingle && videoFolder) {
  const PLAYER = 'https://www.youtube-nocookie.com/embed/ANOevQ_9mPg?autoplay=1&rel=0';
  for (const [profile, root, index] of bothWays(videoSingle, videoFolder)) {
    const label = `video ${profile}`;
    const site = await host(root, index);
    const ctx = await browser.newContext();
    const provider = [];
    const elsewhere = [];
    await ctx.route('**/*', (route) => {
      const url = route.request().url();
      if (url.startsWith('https://www.youtube-nocookie.com/')) {
        provider.push(url);
        return route.fulfill({
          contentType: 'text/html',
          body: '<!doctype html><title>stub</title><script>document.title = "stub ran"</script>',
        });
      }
      // about:, blob: and data: are the page's own, never a network load.
      if (!url.startsWith(site.origin) && !/^(about|blob|data):/.test(url)) elsewhere.push(url);
      return route.continue();
    });
    await ctx.addInitScript(() => {
      window.__csp = [];
      document.addEventListener('securitypolicyviolation', (e) => {
        if (e.blockedURI.endsWith('/favicon.ico')) return;
        window.__csp.push(`${e.violatedDirective} ${e.blockedURI}`);
      });
    });
    const page = await ctx.newPage();
    await page.goto(`${site.origin}/`);
    await scrollThrough(page);
    const fig = page.locator('figure[data-widget="fig-clip"]');
    await until(async () => (await fig.getAttribute('data-state')) === 'ready' || null);
    // The runtime's document: in a single-file bundle it sits inside the
    // widget's policy wrapper, one frame deeper.
    const runtime = await until(async () => {
      for (const f of page.frames()) if (await f.$('#play').catch(() => null)) return f;
      return null;
    });
    check(
      `${label}: the widget shows its play button and no player before a click`,
      (await runtime.locator('#play').isVisible()) &&
        (await fig.locator('iframe.m-player').count()) === 0 &&
        provider.length === 0,
      provider.join(' '),
    );
    await runtime.locator('#play').click();
    const frame = await until(
      async () =>
        page.frames().find((f) => f.url().startsWith('https://www.youtube-nocookie.com/')) ?? null,
    );
    const box = async (sel) => fig.locator(sel).first().boundingBox();
    const [w, pl] = [await box('.frame iframe:not(.m-player)'), await box('iframe.m-player')];
    const attrs = await fig.locator('iframe.m-player').evaluate((f) => ({
      src: f.getAttribute('src'),
      sandbox: f.getAttribute('sandbox'),
      referrer: f.getAttribute('referrerpolicy'),
      focused: document.activeElement === f,
    }));
    check(
      `${label}: the click frames the player over the whole widget, focused`,
      !!w &&
        !!pl &&
        Math.abs(w.x - pl.x) < 1 &&
        Math.abs(w.y - pl.y) < 1 &&
        Math.abs(w.width - pl.width) < 1 &&
        Math.abs(w.height - pl.height) < 1 &&
        attrs.src === PLAYER &&
        attrs.focused &&
        attrs.sandbox === 'allow-scripts allow-same-origin allow-popups allow-presentation' &&
        attrs.referrer === 'strict-origin-when-cross-origin',
      JSON.stringify({ w, pl, attrs }),
    );
    check(
      `${label}: the provider page loads and runs in that frame`,
      !!frame &&
        provider.length === 1 &&
        (await until(async () => (await frame.title()) === 'stub ran' || null, 10_000)) === true,
      provider.join(' '),
    );
    // The bridge itself, from inside the widget: move, close, and a
    // provider the runtime does not declare.
    const ask = (msg) =>
      runtime.evaluate(
        (m) =>
          new Promise((done) => {
            const on = (e) => {
              if (e.data && e.data.type === 'player') {
                removeEventListener('message', on);
                done(e.data.state);
              }
            };
            addEventListener('message', on);
            parent.postMessage({ mfw: 1, ...m }, '*');
            setTimeout(() => done('no answer'), 3000);
          }),
        msg,
      );
    await runtime.evaluate(() =>
      parent.postMessage({ mfw: 1, type: 'player-move', rect: [10, 20, 100, 50] }, '*'),
    );
    const moved = await until(async () => {
      const b = await box('iframe.m-player');
      return b && Math.abs(b.x - w.x - 10) < 1 && Math.abs(b.width - 100) < 1 ? b : null;
    }, 5_000);
    check(`${label}: player-move places the player again`, !!moved, JSON.stringify(moved));
    const closed = await ask({ type: 'player-close' });
    check(
      `${label}: player-close removes it and answers closed`,
      closed === 'closed' && (await fig.locator('iframe.m-player').count()) === 0,
      closed,
    );
    const refused = await ask({
      type: 'player-open',
      provider: 'vimeo',
      video: '76979871',
      rect: [0, 0, 100, 50],
    });
    const badId = await ask({
      type: 'player-open',
      provider: 'youtube',
      video: 'x"><script>',
      rect: [0, 0, 100, 50],
    });
    check(
      `${label}: an undeclared provider and a bad id are refused`,
      refused === 'refused' &&
        badId === 'refused' &&
        (await fig.locator('iframe.m-player').count()) === 0,
      `${refused} ${badId}`,
    );
    check(
      `${label}: nothing is requested beyond the bundle and the provider`,
      elsewhere.length === 0,
      elsewhere.join(' '),
    );
    const csp = await page.evaluate(() => window.__csp);
    check(`${label}: no CSP violation`, csp.length === 0, JSON.stringify(csp));
    await ctx.close();
    site.server.close();
  }
} else if (videoSingle || videoFolder) {
  check('video cells need --video-single and --video-folder together', false);
}

// ---- extends: chart@1 with its tooltip replaced ----
// --extends-proof is the extends paper's single-file bundle
// (tests/papers.rs), whose chart runs chart-tip@1: chart@1's
// files and manifest with its own tooltip.js on top. The chart draws as
// chart@1 does, and hovering a mark shows the extender's tooltip.
if (extendsProof) {
  const site = await host(join(extendsProof, '..'), extendsProof);
  const { ctx, page } = await opened(`${site.origin}/`);
  check(
    'extends: the chart extending chart@1 reaches live',
    !!(await liveAll(page, ['fig-chart'])),
  );
  const { found, shown, text } = await chartTip(page);
  check(
    "extends: hovering a mark shows the extender's tooltip, not chart@1's",
    found && shown && text.startsWith('Point: '),
    JSON.stringify(text.slice(0, 120)),
  );
  const csp = await violations(page);
  check('extends: no CSP violation', csp.length === 0, JSON.stringify(csp));
  await ctx.close();
  site.server.close();
}

// ---- custom runtimes, red: a scan-failed runtime is poster-only ----
// --custom-proof-bad points at the runtime-bad paper's single-file bundle
// (tests/papers.rs): bad-cdn@1 invalid and poster-only, no custom runtime
// listed. The scan error can never be approved: the page mounts no frame for
// it, shows the note, and reports no CSP violation.
if (customProofBad) {
  const badManifest = manifestOf(readFileSync(customProofBad, 'utf8'));
  const badW = badManifest.widgets.find((w) => w.runtime === 'bad-cdn@1') ?? {};
  check(
    'bad-cdn proof: no custom runtime listed, the scan-failed widget falls back to runtime-invalid',
    Object.values(badManifest.runtimes ?? {}).every((e) => e.builtin === true) &&
      badW.fallback === 'runtime-invalid',
    badManifest.widgets
      .map((w) => `${w.id}:${w.runtime ?? w.type}=${w.fallback ?? 'live'}`)
      .join(','),
  );
  const bad = await host(join(customProofBad, '..'), customProofBad);
  const { ctx: bctx, page: bpage } = await opened(`${bad.origin}/`);
  const bs = await settledOrPoster(bpage);
  check('bad-cdn proof: the page settles with every widget live or poster-only', !!bs);
  const bst = await bpage.evaluate((id) => {
    const fig = document.querySelector(`figure[data-widget="${id}"]`);
    return {
      state: fig?.dataset.state ?? null,
      frames: fig?.querySelectorAll(':scope iframe').length ?? null,
      posterShown:
        fig == null ? null : getComputedStyle(fig.querySelector('.poster')).display !== 'none',
      note: fig?.querySelector('.m-widget-note')?.textContent?.trim() ?? null,
    };
  }, badW.id);
  check(
    'bad-cdn proof: the invalid runtime mounts no frame, keeps its poster, and says validation failed',
    bst.state === 'poster-only' &&
      bst.frames === 0 &&
      bst.posterShown === true &&
      bst.note?.includes('bad-cdn@1') &&
      bst.note?.includes('did not pass validation'),
    JSON.stringify(bst),
  );
  check(
    'bad-cdn proof: the reader CSP is the single-file policy with no violations',
    bs?.csp === SINGLE_CSP && (await violations(bpage)).length === 0,
    JSON.stringify([bs?.csp?.slice(0, 60), await violations(bpage)]),
  );
  await bctx.close();
}

// ---- scripts off: the posters and captions stay ----
{
  const ctx = await browser.newContext({ javaScriptEnabled: false });
  const page = await ctx.newPage();
  await page.goto(`${single.origin}/`);
  const posters = await page.evaluate(() =>
    [...document.querySelectorAll('figure[data-widget] .poster')].map(
      (i) => getComputedStyle(i).display !== 'none' && i.complete && i.naturalWidth > 0,
    ),
  );
  check(
    'scripts off: every widget shows its poster and no frame is mounted',
    posters.length === ids.length &&
      posters.every(Boolean) &&
      (await page.locator('iframe').count()) === 0,
    JSON.stringify(posters),
  );
  check(
    'scripts off: the noscript note is in the page and the pdf link is a data url',
    singleHtml.includes('<noscript>') &&
      (await page.getAttribute('#pdf-link', 'href')).startsWith('data:application/pdf'),
  );
  await ctx.close();
}

// ---- controls: the browser enforces what the page asks for ----
async function probes(origin, label, expectNavLeak) {
  const { ctx, page } = await opened(origin);
  await until(async () => (await inspect(page)).frames.every((f) => f.live));
  const readsParent = (sandbox) =>
    page.evaluate(async (sb) => {
      const f = document.createElement('iframe');
      if (sb !== null) f.setAttribute('sandbox', sb);
      f.srcdoc = '<script>try{parent.document.title="PWNED"}catch(e){}<' + '/script>';
      document.body.append(f);
      for (let i = 0; i < 40; i++) {
        if (document.title === 'PWNED') break;
        await new Promise((r) => setTimeout(r, 100));
      }
      const hit = document.title === 'PWNED';
      document.title = 'reader';
      f.remove();
      return hit;
    }, sandbox);
  check(`${label}: red control, an unsandboxed frame reads its parent`, await readsParent(null));
  check(
    `${label}: red control, allow-scripts allow-same-origin reads its parent`,
    await readsParent('allow-scripts allow-same-origin'),
  );
  check(
    `${label}: green, allow-scripts alone cannot read its parent`,
    !(await readsParent('allow-scripts')),
  );
  check(
    `${label}: the real widget frames are opaque to the reader`,
    await page.evaluate(() =>
      [...document.querySelectorAll('figure[data-widget] iframe')].every((f) => {
        try {
          return f.contentDocument === null;
        } catch {
          return true;
        }
      }),
    ),
  );
  // A sandboxed widget that navigates its own frame off-site.
  const before = leaks.length;
  await page.evaluate((u) => {
    const f = document.createElement('iframe');
    f.setAttribute('sandbox', 'allow-scripts');
    f.srcdoc =
      `<script>setTimeout(function(){location.href=${JSON.stringify(u)}},50)<` + '/script>';
    document.body.append(f);
  }, `${leakOrigin}/nav`);
  await new Promise((r) => setTimeout(r, 2500));
  const leaked = leaks.length - before;
  check(
    expectNavLeak
      ? `${label}: red control, without the reader CSP a widget navigates off-site`
      : `${label}: the reader CSP stops a widget navigating its frame off-site`,
    expectNavLeak ? leaked > 0 : leaked === 0,
    `${leaked} requests`,
  );
  await ctx.close();
}
await probes(`${single.origin}/`, 'single-file', false);
await probes(`${single.origin}/nocsp.html`, 'single-file without CSP', true);
await probes(`${folder.origin}/`, 'folder', false);
await probes(`${folder.origin}/nocsp.html`, 'folder without CSP', true);

check(
  'no request reached the egress listener from the readers or their widgets',
  leaks.every((u) => u === '/nav'),
  leaks.join(','),
);

// ---- declared origins: an embed variant with two html folders ----
if (embedSingle && embedFolder && embedPorts) {
  const tls = { cert: readFileSync(arg('--cert')), key: readFileSync(arg('--key')) };
  const [pa, pb, pu] = embedPorts.split(',').map(Number);
  // Each listener records the paths it served; a page it serves loads one
  // image from its own origin, so `<path>.rendered` proves the frame rendered.
  const hits = { A: [], B: [], U: [] };
  const origins = {};
  const listeners = [];
  for (const [name, port] of [
    ['A', pa],
    ['B', pb],
    ['U', pu],
  ]) {
    const server = createHttpsServer(tls, (req, res) => {
      const path = new URL(req.url, 'https://x').pathname;
      hits[name].push(path);
      if (path.endsWith('.rendered')) {
        res.setHeader('content-type', 'image/png');
        res.end(
          Buffer.from(
            'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFBQIAX8jx0gAAAABJRU5ErkJggg==',
            'base64',
          ),
        );
        return;
      }
      res.setHeader('content-type', 'text/html');
      res.end(`<!doctype html><title>${name}</title><img src="${path}.rendered">`);
    });
    await new Promise((r) => server.listen(port, '127.0.0.1', r));
    listeners.push(server);
    origins[name] = `https://127.0.0.1:${port}`;
  }

  const CSP_META = /<meta http-equiv="Content-Security-Policy"[^>]*>/;
  // The reader script's wrapper policy for a single-file widget; its
  // directive name plus ` *` admits every origin.
  const WRAPPER_POLICY = "var WRAP_DIRECTIVE = 'frame-src";
  const noWrapper = (html) => html.replace(WRAPPER_POLICY, WRAPPER_POLICY + ' *');
  const noReaderCsp = (html) => html.replace(CSP_META, '');
  // Single-file: the widget documents ride in the mfw-widgets island.
  const noWidgetCsp = (html) =>
    html.replace(
      /(<script type="application\/json" id="mfw-widgets">)(.*?)(<\/script>)/s,
      (_, open, body, close) => {
        const docs = JSON.parse(body);
        for (const k of Object.keys(docs)) docs[k] = docs[k].replace(CSP_META, '');
        return open + JSON.stringify(docs).replace(/</g, '\\u003c') + close;
      },
    );
  const singleText = readFileSync(embedSingle, 'utf8');
  const singleVariants = {
    '/': singleText,
    '/nowidgetcsp.html': noWidgetCsp(singleText),
    '/noreadercsp.html': noReaderCsp(singleText),
    '/nocsp.html': noReaderCsp(noWidgetCsp(noWrapper(singleText))),
    // The reader policy without its frame-src: what a reader that ignored
    // the declared origins would ship.
    '/nounion.html': singleText.replace(/; frame-src [^"]*"/, '"'),
    // Each widget's wrapper document without its own policy: what a reader
    // that mounted widgets straight under the union would allow.
    '/nowrapper.html': noWrapper(singleText),
  };
  check(
    'embed: the wrapper-policy red control changes the reader',
    singleVariants['/nowrapper.html'] !== singleText,
  );
  const eSingle = await serve((p) =>
    singleVariants[p] ? { type: 'text/html', body: singleVariants[p] } : null,
  );
  // Folder: under /nwc/ the same bundle is served with every widget
  // document's own policy removed (the reader page keeps its own).
  const eFolder = await serve((p) => {
    const strip = p.startsWith('/nwc/');
    const rel = (strip ? p.slice(4) : p).replace(/^\/$/, '/index.html');
    const r = fileIn(embedFolder, rel);
    return r && strip && rel.startsWith('/widgets/')
      ? { ...r, body: r.body.toString('utf8').replace(CSP_META, '') }
      : r;
  });

  const seen = (o, path) => hits[o].includes(path);
  async function cell(label, url, expect) {
    for (const k of Object.keys(hits)) hits[k].length = 0;
    const { ctx, page } = await opened(url, { ignoreHTTPSErrors: true });
    const mounted = await until(async () => {
      const n = await page.evaluate(
        () =>
          [...document.querySelectorAll('figure[data-widget] iframe')].filter(
            (f) => f.srcdoc || f.getAttribute('src'),
          ).length,
      );
      return n === 2;
    });
    check(`${label}: both embed widgets are mounted`, !!mounted);
    // Wait for every frame that should load to render, then a quiet spell
    // for any that should not.
    const want = Object.entries(expect).filter(([, v]) => v);
    await until(
      async () => want.every(([k]) => seen(k.split(' ')[0], `${k.split(' ')[1]}.rendered`)),
      15_000,
    );
    await new Promise((r) => setTimeout(r, 2000));
    for (const [k, should] of Object.entries(expect)) {
      const [o, path] = k.split(' ');
      const got = seen(o, path);
      const rendered = seen(o, `${path}.rendered`);
      check(
        `${label}: ${path} on ${o} ${should ? 'loads and renders' : 'is blocked (no request)'}`,
        should ? got && rendered : !got && !rendered,
        JSON.stringify(hits),
      );
    }
    await ctx.close();
  }
  const GREEN = {
    'A /w1-declared': true,
    'U /w1-undeclared': false,
    'B /w2-declared': true,
    'A /w2-cross': false,
    'A /w2-selfnav': false, // the wrapper's frame-src names fig-macro's origin only
  };
  await cell('embed single-file over http', `${eSingle.origin}/`, GREEN);
  await cell('embed single-file from file://', pathToFileURL(embedSingle).href, GREEN);
  await cell('embed folder over http', `${eFolder.origin}/`, GREEN); // frame-src 'self'
  // Red controls: remove one policy at a time.
  await cell('embed single-file without widget CSPs', `${eSingle.origin}/nowidgetcsp.html`, {
    'A /w1-declared': true,
    'U /w1-undeclared': false, // the reader's frame-src, inherited by the srcdoc widget
    'B /w2-declared': true,
    'A /w2-cross': false, // the wrapper's policy, inherited too
    'A /w2-selfnav': false,
  });
  await cell('embed single-file without the reader CSP', `${eSingle.origin}/noreadercsp.html`, {
    'A /w1-declared': true,
    'U /w1-undeclared': false, // the widget's own policy and its wrapper's hold
    'B /w2-declared': true,
    'A /w2-cross': false,
    'A /w2-selfnav': false, // the wrapper alone holds
  });
  await cell('embed single-file without the wrapper policy', `${eSingle.origin}/nowrapper.html`, {
    'A /w1-declared': true,
    'U /w1-undeclared': false,
    'B /w2-declared': true,
    'A /w2-cross': false, // fig-macro's own policy
    'A /w2-selfnav': true, // red: the reader's union admits fig-embed's origin
  });
  await cell(
    'embed single-file whose reader lacks the frame-src union',
    `${eSingle.origin}/nounion.html`,
    {
      'A /w1-declared': false, // a srcdoc widget inherits the reader's policy
      'U /w1-undeclared': false,
      'B /w2-declared': false,
      'A /w2-cross': false,
      'A /w2-selfnav': false,
    },
  );
  await cell('embed single-file with no CSP at all', `${eSingle.origin}/nocsp.html`, {
    'A /w1-declared': true,
    'U /w1-undeclared': true, // red: the undeclared origin loads
    'B /w2-declared': true,
    'A /w2-cross': true,
    'A /w2-selfnav': true,
  });
  await cell('embed folder without widget CSPs', `${eFolder.origin}/nwc/`, {
    'A /w1-declared': true,
    'U /w1-undeclared': true, // red: a folder widget does not inherit the reader policy
    'B /w2-declared': true,
    'A /w2-cross': true,
    'A /w2-selfnav': false, // the folder reader's frame-src 'self'
  });
  for (const s of listeners) s.close();
  eSingle.server.close();
  eFolder.server.close();
} else if (embedSingle || embedFolder || embedPorts) {
  check('embed cells need --embed-single, --embed-folder and --embed-ports together', false);
}

// ---- params bridge: protocol 2 relay over a synthetic page ----
// A single-file page around the real reader.js with four sandboxed widgets
// that speak the bridge by hand: `owner` owns the param `gain` (local `k`),
// `binder` and `late` bind it (local `g`), `old` binds it but speaks
// protocol 1, `page` is an html folder reading `gain` read-only. Protocol 2
// frames get the param in init (writable only for the owner), protocol 1
// frames get protocol 1 and no param or selection messages, a change reaches
// every other binder under its local name and never the writer, a widget
// mounted later starts at the current value, and each refused write
// (non-owner, outside the rules, unbound name) is dropped with a warning.
// Selections ride the same frames: `span` (interval, any binder sets it)
// and `pick` (keys, `binder` alone).
{
  // A widget document: records its init and the param messages it hears, and
  // (the owner) tries one good write and three refused ones.
  const widgetDoc = (role, proto2) => `<!doctype html><meta charset="utf-8"><script>
window.__role = ${JSON.stringify(role)}; window.__got = []; window.__sel = []; window.__init = null;
function post(m) { m.mfw = 1; parent.postMessage(m, '*'); }
window.__set = function (name, value) { post({ type: 'param-set', name: name, value: value }); };
window.__select = function (name, value) { post({ type: 'select', name: name, value: value }); };
addEventListener('message', function (e) {
  var d = e.data;
  if (e.source !== parent || !d || d.mfw !== 1) return;
  if (d.type === 'init') {
    window.__init = {
      protocol: d.protocol,
      params: d.params === undefined ? null : d.params,
      selections: d.selections === undefined ? null : d.selections,
    };
    post({ type: 'status', state: 'loaded' });
    if (__role === 'owner') {
      __set('k', 4); __set('k', 99); __set('k', 'x'); __set('nope', 1);
      __select('s', [3, 1]); __select('s', ['a', 'b']); __select('zz', null); __select('s', [1, 3]);
    }
    if (__role === 'binder') __set('g', 7);
    if (__role === 'page') __set('level', 2);
  } else if (d.type === 'param') window.__got.push([d.name, d.value]);
  else if (d.type === 'selection') window.__sel.push([d.name, d.value]);
});
post(${proto2} ? { type: 'ready', protocols: [1, 2] } : { type: 'ready' });
</script><p>${role}</p>`;

  const widgets = [
    { id: 'owner', proto2: true, binds: { k: 'gain' }, picks: { s: 'span' } },
    { id: 'binder', proto2: true, binds: { g: 'gain' }, picks: { b: 'span', p: 'pick' } },
    { id: 'old', proto2: false, binds: { g: 'gain' }, picks: { b: 'span' } },
    { id: 'page', proto2: true, html: true, binds: { level: 'gain' } },
    { id: 'late', proto2: true, binds: { g: 'gain' }, picks: { b: 'span' } },
  ];
  const manifest = {
    runtimes: { 'probe@1': {}, 'html:widgets/page': {} },
    assets: {},
    params: {
      gain: { type: 'number', default: 1, minimum: 0, maximum: 10, step: 0.5, owner: 'owner' },
    },
    selections: { span: { kind: 'interval' }, pick: { kind: 'keys' } },
    widgets: widgets.map((w) =>
      w.html
        ? { id: w.id, type: 'custom', runtime: 'html:widgets/page', sources: {}, params: w.binds }
        : {
            id: w.id,
            type: 'custom',
            runtime: 'probe@1',
            sources: {},
            params: w.binds,
            ...(w.picks ? { selections: w.picks } : {}),
          },
    ),
  };
  const docs = Object.fromEntries(widgets.map((w) => [w.id, widgetDoc(w.id, w.proto2)]));
  const figure = (id) =>
    `<figure data-widget="${id}"><div class="frame" style="height:120px"></div><img alt="${id}"></figure>`;
  const json = (v) => JSON.stringify(v).replace(/</g, '\\u003c');
  const reader = readFileSync(
    new URL('../embed-runtime/reader/reader.js', import.meta.url),
    'utf8',
  ).replace('__FOLDER__', 'false');
  const pageHtml = `<!doctype html><html lang="en"><head><meta charset="utf-8"><title>params</title></head>
<body class="m-reader"><main>${figure('owner')}${figure('binder')}${figure('old')}${figure('page')}
<div style="height:4000px"></div>${figure('late')}</main>
<script type="application/json" id="mfw-manifest">${json(manifest)}</script>
<script type="application/json" id="mfw-widgets">${json(docs)}</script>
<script type="application/json" id="mfw-theme">${json({ light: {}, dark: {} })}</script>
<script>${reader}</script></body></html>`;

  const dir = mkdtempSync(join(tmpdir(), 'maleficium-params-'));
  const file = join(dir, 'index.html');
  writeFileSync(file, pageHtml);

  const tab = await browser.newPage();
  const warnings = [];
  tab.on('console', (m) => {
    if (m.type() === 'warning' && m.text().startsWith('maleficium:')) warnings.push(m.text());
  });
  await tab.goto(pathToFileURL(file).href);
  // Each widget's frame, found by the role its document records.
  const frameOf = async (role) => {
    for (const f of tab.frames()) {
      try {
        if ((await f.evaluate(() => window.__role)) === role) return f;
      } catch {
        /* a frame still loading, or the wrapper */
      }
    }
    return null;
  };
  const state = async (role) => {
    const f = await frameOf(role);
    return f
      ? f.evaluate(() => ({ init: window.__init, got: window.__got, sel: window.__sel }))
      : null;
  };
  const at = (s) => `params bridge: ${s}`;

  const ready = await until(async () => {
    const all = await Promise.all(['owner', 'binder', 'old', 'page'].map(state));
    return all.every((s) => s && s.init) ? all : null;
  });
  check(at('the four widgets in view start'), !!ready, JSON.stringify(ready));
  const [owner, binder, old, page] = ready ?? [{}, {}, {}, {}];
  check(
    at('the owner gets its param in init, writable'),
    owner.init?.protocol === 2 &&
      owner.init.params?.k?.writable === true &&
      owner.init.params.k.maximum === 10,
    JSON.stringify(owner.init),
  );
  check(
    at('a binder gets it read-only under its local name'),
    binder.init?.protocol === 2 &&
      binder.init.params?.g?.writable === false &&
      !('k' in binder.init.params),
    JSON.stringify(binder.init),
  );
  check(
    at('a protocol 1 widget gets protocol 1 and no params or selections'),
    old.init?.protocol === 1 && old.init.params === null && old.init.selections === null,
    JSON.stringify(old.init),
  );
  // The owner sets `span` to [1, 3] once its own init arrives, so a binder
  // mounted after that set starts at [1, 3] instead of null.
  const binderSpan = (v) =>
    `{"b":{"kind":"interval","value":${v}},"p":{"kind":"keys","value":null}}`;
  check(
    at('init carries each bound selection, kind and value, under its local name'),
    JSON.stringify(owner.init?.selections) === '{"s":{"kind":"interval","value":null}}' &&
      [binderSpan('null'), binderSpan('[1,3]')].includes(JSON.stringify(binder.init?.selections)),
    JSON.stringify([owner.init?.selections, binder.init?.selections]),
  );
  check(
    at('an html folder reads its bound param read-only'),
    page.init?.protocol === 2 &&
      page.init.params?.level?.writable === false &&
      JSON.stringify(page.init.selections) === '{}',
    JSON.stringify(page.init),
  );

  // The owner's first write (4) reaches the binder by init or by message.
  const seen = (s) => (s.got.length ? s.got[s.got.length - 1][1] : s.init.params.g.value);
  check(
    at("the binder follows the owner's write"),
    (await until(async () => seen(await state('binder')) === 4)) === true,
  );

  const of = await frameOf('owner');
  await of.evaluate(() => window.__set('k', 6.5));
  const b = await until(async () => {
    const s = await state('binder');
    return s.got.some(([n, v]) => n === 'g' && v === 6.5) ? s : null;
  });
  check(
    at('a later change reaches the binder under its local name'),
    !!b,
    JSON.stringify(await state('binder')),
  );
  const o = await state('owner');
  check(at('the owner hears no echo of its own change'), o.got.length === 0, JSON.stringify(o.got));
  check(at('a protocol 1 widget hears no param message'), (await state('old')).got.length === 0);

  // Selections: the owner's one good set ([1, 3]) reaches the binder by
  // init or message, then the binder's own sets reach the owner.
  const spanOf = (s, local) =>
    s.sel
      .filter(([n]) => n === local)
      .map(([, v]) => JSON.stringify(v))
      .pop() ?? JSON.stringify(s.init.selections[local].value);
  check(
    at("a binder follows another binder's selection"),
    (await until(async () => spanOf(await state('binder'), 'b') === '[1,3]')) === true,
    JSON.stringify(await state('binder')),
  );
  const bf = await frameOf('binder');
  await bf.evaluate(() => window.__select('b', [2, 5]));
  check(
    at('any binder may set it, and the others hear it under their own name'),
    (await until(async () => spanOf(await state('owner'), 's') === '[2,5]')) === true,
    JSON.stringify(await state('owner')),
  );
  check(
    at('a setter hears no echo of its own selection'),
    !(await state('binder')).sel.some(([, v]) => JSON.stringify(v) === '[2,5]') &&
      !(await state('owner')).sel.some(([, v]) => JSON.stringify(v) === '[1,3]'),
    JSON.stringify([(await state('owner')).sel, (await state('binder')).sel]),
  );
  check(
    at('a protocol 1 widget hears no selection message'),
    (await state('old')).sel.length === 0,
  );
  check(
    at('a selection nobody else binds reaches nobody'),
    (await bf.evaluate(() => window.__select('p', ['x', 2]))) === undefined &&
      !(await state('owner')).sel.some(([n]) => n === 'p'),
  );

  await tab.evaluate(() => document.querySelector('figure[data-widget="late"]').scrollIntoView());
  const late = await until(async () => (await state('late'))?.init);
  check(
    at('a widget mounted later starts at the current value'),
    late?.params?.g?.value === 6.5 && JSON.stringify(late?.selections?.b?.value) === '[2,5]',
    JSON.stringify(late),
  );
  await bf.evaluate(() => window.__select('b', null));
  check(
    at('null clears the selection for every binder'),
    (await until(async () => {
      const [o, l] = await Promise.all([state('owner'), state('late')]);
      return spanOf(o, 's') === 'null' && spanOf(l, 'b') === 'null';
    })) === true,
  );

  await until(async () => warnings.length >= 8, 5_000);
  const has = (s) => warnings.some((w) => w.includes(s));
  check(
    at('refused writes are dropped and logged'),
    warnings.length === 8 &&
      has('widget binder cannot set param g: it belongs to owner') &&
      has('widget page cannot set param level: it belongs to owner') &&
      has('widget owner cannot set selection zz: it binds no such selection') &&
      warnings.filter((w) =>
        w.includes('owner cannot set selection s: the value is not a [low, high] range'),
      ).length === 2 &&
      has('widget owner cannot set param nope: it binds no such param') &&
      warnings.filter((w) => w.includes('owner cannot set param k: the value breaks its rules'))
        .length === 2,
    JSON.stringify(warnings),
  );
  check(
    at('no refused value reached a binder'),
    !(await state('binder')).got.some(([, v]) => v === 99 || v === 'x' || v === 7),
  );
  await tab.close();
  rmSync(dir, { recursive: true, force: true });
}

await browser.close();
single.server.close();
folder.server.close();
leakServer.close();
finish('READER RUN');
