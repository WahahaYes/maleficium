// Reader check: a headless browser (Firefox unless --browser says otherwise) loads the index.html of an exported
// single-file bundle (over http and from file://) and of a folder bundle (over
// http). Asserts widgets mount
// lazily (a figure below the fold stays its poster, with no frame and, in a
// folder, no request for its document, until scrolled to), every widget frame
// is mounted once inside the reflowed article with exactly the widget sandbox,
// every widget reaches ready (its poster is then replaced), the poster is
// shown with scripts off, the article itself (title, headings, one contents
// nav, footnotes collected into a list, the pdf offered as a download link
// under the title, as main.tex's \maleficiumpdflink{top} asks, and not
// embedded; the folder's link is followed once), the page's own policy, no
// request beyond the bundle's own files, and the sandbox controls: an
// unsandboxed and an allow-same-origin frame read their parent (red), a frame
// with the widget sandbox does not. A widget reaches the network from both
// exports and not from the Article tab's page (--article), and a folder's
// widget page opened at its own address runs with no origin.
//
//   node e2e/reader-run.mjs --single <file.html> --folder <dir> --article <file.html> [--browser chromium|firefox|webkit]
//
// make test-papers exports the bundles (tests/papers.rs) and calls this with them. Needs a
// browser for playwright-core (npx playwright-core install firefox chromium webkit).
//
// With --video-single and --video-folder it plays fig-clip, a youtube@1
// widget, in each profile, the provider answered by a stub: nothing is
// requested before the click, and after it the page frames the player over
// the widget; it moves, closes, and refuses a provider the runtime does not
// declare.
//
// With --folders it reads the folders paper's exports in dark mode, the folder
// one from file:// too, and its Article tab page (see "folder widgets").
import { existsSync, readFileSync, statSync } from 'node:fs';
import { createServer } from 'node:http';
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
const kitSingle = arg('--kit-single');
const kitFolder = arg('--kit-folder');
const extendsProof = arg('--extends-proof');
const videoSingle = arg('--video-single');
const videoFolder = arg('--video-folder');
const folderDir = arg('--folder');
const foldersDir = arg('--folders');
const articleFile = arg('--article');
// Headless Firefox refuses WebGL on a software renderer (Mesa llvmpipe on a
// GPU-less CI runner), which leaves the model widget in error; force it on.
const browser = await launch(
  'e2e/reader-run.mjs --single <file.html> --folder <dir> --article <file.html>',
  ['--single', '--folder', '--article'],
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

// The sandbox of every widget's frame.
const SANDBOX =
  'allow-scripts allow-popups allow-popups-to-escape-sandbox allow-downloads allow-forms allow-modals';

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

// One static host per bundle. `hosted` serves the same index.html with a
// host's head script that sets the colour mode to dark and a host's header
// before <main>; `inline` with paper.reader.contents set to inline in its
// manifest (the nav already sits after the abstract, where the exporter puts
// an inline list).
const pages = {
  '/': (html) => html,
  '/index.html': (html) => html,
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
// A bundle's page of widget `w`, from the bundle's root.
const pageOf = (w) => (w.folder ? `/${w.folder}/index.html` : `/${w.entry}`);
const host = (root, indexFile) =>
  serve((rel) =>
    pages[rel]
      ? { type: 'text/html', body: pages[rel](readFileSync(indexFile, 'utf8')) }
      : fileIn(root, rel),
  );

// An Article tab page, at /article.html in the frame ArticleView gives it.
const articleHost = (file) =>
  serve((path) =>
    path === '/'
      ? {
          type: 'text/html',
          body: '<!doctype html><iframe sandbox="allow-scripts" src="/article.html" style="width:900px;height:900px"></iframe>',
        }
      : path === '/article.html'
        ? { type: 'text/html', body: readFileSync(file, 'utf8') }
        : null,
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

// The page framed over widget figure `fig`, as [x, y, width, height] from the
// widget's own frame, or null. One read of both, so a scroll cannot part them.
const overRect = (fig) =>
  fig.evaluate((figure) => {
    const over = figure.querySelector('iframe.m-over');
    if (!over) return null;
    const a = over.getBoundingClientRect();
    const b = figure.querySelector('.frame iframe:not(.m-over)').getBoundingClientRect();
    return [a.x - b.x, a.y - b.y, a.width, a.height];
  });
const isRect = (rect, want) => !!rect && rect.every((v, i) => Math.abs(v - want[i]) < 1);

// What a loaded reader looks like, read from its live DOM.
// A chart widget's hover tooltip (`#tip`): whether the page has one, whether
// hovering its marks shows it, and its text.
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
          id: f.dataset.widget,
          // A placeholder is a box, not an image: its alt text is its label.
          alt: ((p) => p?.getAttribute('alt') ?? p?.getAttribute('aria-label') ?? '')(
            f.querySelector('.poster'),
          ),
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
      pdfLinkTop: (() => {
        const a = document.getElementById('pdf-link');
        const h = document.querySelector('article h2.ltx_title');
        return (
          !!a?.closest('article') &&
          !!h &&
          !!(a.compareDocumentPosition(h) & Node.DOCUMENT_POSITION_FOLLOWING)
        );
      })(),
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
    const pageFor = Object.fromEntries(folderManifest.widgets.map((w) => [w.id, pageOf(w)]));
    const early = far.filter((f) => requests.includes(pageFor[f.id]));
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
    `${label}: every frame has exactly the widget sandbox`,
    s.frames.every((f) => f.sandbox === SANDBOX) && !s.anyUnsafeFrame,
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
    `${label}: the pdf is not embedded`,
    !s.pdfEmbedded,
    JSON.stringify([s.pdfLink, s.pdfEmbedded]),
  );
  check(
    `${label}: the pdf link sits in the article, before the first section`,
    s.pdfLinkTop,
    JSON.stringify(s.pdfLink),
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
    `${label}: each poster carries its alt text, which no caption repeats; fig-plotly gave none`,
    s.frames.every((f) =>
      f.id === 'fig-plotly' ? f.alt === '' : f.alt.trim().length > 0 && !f.caption.includes(f.alt),
    ),
    JSON.stringify(s.frames.map((f) => [f.alt, f.caption])),
  );
  check(
    `${label}: every widget frame sits on the opaque figure plate`,
    s.frames.length > 0 &&
      s.plateToken !== 'rgba(0, 0, 0, 0)' &&
      s.frames.every((f) => f.plate.opaque),
    JSON.stringify([s.plateToken, s.frames.map((f) => f.plate.bg)]),
  );
  // Chart hover tooltip.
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
  check(`${label}: the page's policy is its profile's`, s.csp === expectCsp, s.csp);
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
// The fixture's chart@1 and table@1 run on the kit: a folder mounts kit
// widgets as srcdoc, so its page's policy carries what they inherit: their
// media and WebAssembly. A single file has no policy.
const FOLDER_CSP = constant('FOLDER_READER_POLICY')
  .replace('font-src', 'media-src data: blob:; font-src')
  .replace("'unsafe-inline'; style-src", "'unsafe-inline' 'wasm-unsafe-eval'; style-src");

// ---- the three loads ----
const sH = await reader('single-file over http', `${single.origin}/`, undefined);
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

const sF = await reader('single-file from file://', pathToFileURL(singleFile).href, undefined);
await sF.ctx.close();

const fH = await reader('folder over http', `${folder.origin}/`, FOLDER_CSP, folder.requests);
check(
  'folder over http: the pdf link is paper.pdf beside the page',
  fH.s.pdfLink === 'paper.pdf',
  JSON.stringify(fH.s.pdfLink),
);
check(
  'folder over http: only bundle files were requested',
  folder.requests.every(
    (p) => p === '/' || p === '/favicon.ico' || /^\/(assets|widgets|figures|kit)\//.test(p),
  ),
  folder.requests.join(','),
);
{
  const [download] = await Promise.all([
    fH.page.waitForEvent('download', { timeout: 15000 }),
    fH.page.click('#pdf-link'),
  ]);
  const saved = await download.path();
  const head = saved ? readFileSync(saved).subarray(0, 5).toString() : '';
  check(
    'folder over http: following the pdf link downloads paper.pdf',
    download.suggestedFilename() === 'paper.pdf' &&
      head === '%PDF-' &&
      folder.requests.includes('/paper.pdf'),
    JSON.stringify([download.suggestedFilename(), head, folder.requests.slice(-3)]),
  );
}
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

// ---- the model and the chart under input ----
// The model's snapshot (asked for over the bridge) follows the reader into
// dark mode and changes as a drag orbits its camera. A sibling frame posting
// a forged init and a magenta theme to every frame reaches none of them.
// Hovering the chart's bar fires its mouseover param (a red stroke) and shows
// the tooltip; leaving hides it. In print each live widget gives its place
// back to its poster.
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
  await page.emulateMedia({ media: 'print' });
  const printed = await page.evaluate(() => {
    const shows = (e) => getComputedStyle(e).display !== 'none';
    return [...document.querySelectorAll('figure[data-widget]')].map((f) => [
      f.classList.contains('live'),
      shows(f.querySelector('.poster')),
      [...f.querySelectorAll('iframe')].some(shows),
    ]);
  });
  check(
    'input: print shows every poster and no live view',
    printed.some(([live]) => live) && printed.every(([, poster, frame]) => poster && !frame),
    JSON.stringify(printed),
  );
  await ctx.close();
}

// ---- custom runtimes: one live widget, one fallback poster ----
// --custom-proof points at the runtime paper's single-file bundle
// (tests/papers.rs exports it): heatmap@1 installed and live, stl-viewer@1
// missing and poster-only.
if (customProof) {
  const proofManifest = manifestOf(readFileSync(customProof, 'utf8'));
  check(
    'custom proof: the manifest carries the installed runtime entry, flagged a package',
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
    'custom proof: the installed runtime mounts live in the widget sandbox',
    st.heatLive === true && st.heatSandbox === SANDBOX && st.heatPosterShown === false,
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
    'custom proof: no CSP violation',
    (await violations(page)).length === 0,
    JSON.stringify(await violations(page)),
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
    const runtime = await until(async () => {
      for (const f of page.frames()) if (await f.$('#play').catch(() => null)) return f;
      return null;
    });
    check(
      `${label}: the widget shows its play button and no player before a click`,
      (await runtime.locator('#play').isVisible()) &&
        (await fig.locator('iframe.m-over').count()) === 0 &&
        provider.length === 0,
      provider.join(' '),
    );
    await runtime.locator('#play').click();
    const frame = await until(
      async () =>
        page.frames().find((f) => f.url().startsWith('https://www.youtube-nocookie.com/')) ?? null,
    );
    const at = await overRect(fig);
    const whole = await fig
      .locator('.frame iframe:not(.m-over)')
      .evaluate((f) => [0, 0, f.getBoundingClientRect().width, f.getBoundingClientRect().height]);
    const attrs = await fig.locator('iframe.m-over').evaluate((f) => ({
      src: f.getAttribute('src'),
      sandbox: f.getAttribute('sandbox'),
      referrer: f.getAttribute('referrerpolicy'),
      focused: document.activeElement === f,
    }));
    check(
      `${label}: the click frames the player over the whole widget, focused`,
      isRect(at, whole) &&
        attrs.src === PLAYER &&
        attrs.focused &&
        attrs.sandbox === 'allow-scripts allow-same-origin allow-popups allow-presentation' &&
        attrs.referrer === 'strict-origin-when-cross-origin',
      JSON.stringify({ at, whole, attrs }),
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
      const rect = await overRect(fig);
      return isRect(rect, [10, 20, 100, 50]) ? rect : null;
    }, 5_000);
    check(`${label}: player-move places the player again`, !!moved, JSON.stringify(moved));
    const closed = await ask({ type: 'player-close' });
    check(
      `${label}: player-close removes it and answers closed`,
      closed === 'closed' && (await fig.locator('iframe.m-over').count()) === 0,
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
        (await fig.locator('iframe.m-over').count()) === 0,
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

// ---- scripts off: the posters and captions stay ----
{
  const ctx = await browser.newContext({ javaScriptEnabled: false });
  const page = await ctx.newPage();
  await page.goto(`${single.origin}/`);
  const posters = await page.evaluate(() =>
    [...document.querySelectorAll('figure[data-widget] .poster')].map(
      (p) =>
        getComputedStyle(p).display !== 'none' &&
        (p instanceof HTMLImageElement
          ? p.complete && p.naturalWidth > 0
          : p.textContent === 'Interactive figure' && p.offsetHeight > 0),
    ),
  );
  check(
    'scripts off: every widget shows its poster or its placeholder and no frame is mounted',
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
async function probes(origin, label) {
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
    `${label}: green, a frame with the widget sandbox cannot read its parent`,
    !(await readsParent(SANDBOX)),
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
  await ctx.close();
}
await probes(`${single.origin}/`, 'single-file');
await probes(`${folder.origin}/`, 'folder');

// ---- folder widgets ----
// --folders holds the folders paper as tests/papers.rs exports it: `one` and
// `two` show one folder with different options, `fixed` has only fixed content
// and names another site's script, and `tall` is always taller than its frame.
if (foldersDir) {
  const LIBRARY = 'https://cdn.example.org:8443/library.js';
  const PLAYER = 'https://player.example/watch?v=1';
  const LABELS = { one: 'plain', two: 'a & b# 50%+c_d' };
  // The widget's own frame, once it is live.
  const widgetFrame = async (reader, id) => {
    const fig = reader.locator(`figure[data-widget="${id}"]`);
    await fig.scrollIntoViewIfNeeded();
    await until(async () => (await fig.getAttribute('data-state')) === 'ready');
    return (await fig.locator('iframe').first().elementHandle()).contentFrame();
  };
  // Posts a message as the widget does; the reader's `embed` answer.
  const ask = (frame, message) =>
    frame.evaluate(
      (m) =>
        new Promise((done) => {
          const heard = (e) => {
            if (e.data?.type !== 'embed') return;
            removeEventListener('message', heard);
            done(e.data.state);
          };
          addEventListener('message', heard);
          parent.postMessage({ mfw: 1, ...m }, '*');
          setTimeout(() => done('no answer'), 3000);
        }),
      message,
    );
  const FULL = [0, 0, 300, 150];
  const open = (frame, url, rect = FULL) => ask(frame, { type: 'embed-open', url, rect });
  // What the widget drew and set, and the token it should have.
  const look = (frame) =>
    frame.evaluate(() => {
      const root = document.documentElement;
      const [r, g, b] = document
        .querySelector('canvas')
        .getContext('2d')
        .getImageData(5, 5, 1, 1).data;
      return {
        mode: root.dataset.theme,
        scheme: root.style.colorScheme,
        token: getComputedStyle(root).getPropertyValue('--m-color-text').toLowerCase(),
        drawn: `#${[r, g, b].map((v) => v.toString(16).padStart(2, '0')).join('')}`,
      };
    });

  const folderRoot = join(foldersDir, 'folder');
  const sites = [
    await host(folderRoot, join(folderRoot, 'index.html')),
    await host(foldersDir, join(foldersDir, 'single.html')),
  ];
  // A name, not a number, so that it can end in a dot.
  const [inFolder, inSingle] = sites.map((site) => site.origin.replace('127.0.0.1', 'localhost'));
  for (const [label, origin, url] of [
    ['folder', inFolder, `${inFolder}/`],
    ['single-file', inSingle, `${inSingle}/`],
    ['folder from file://', null, pathToFileURL(join(folderRoot, 'index.html')).href],
  ]) {
    const ctx = await cspContext(browser, {
      colorScheme: 'dark',
      viewport: { width: 900, height: 700 },
    });
    // When each widget's page got its first theme and each figure went live,
    // and the origin each page framed over a widget says it has. The reader
    // hears a widget ask for its theme a second late, as a busy page would.
    await ctx.addInitScript(() => {
      const late = (e) => {
        if (!e.isTrusted || self !== top || e.data?.type !== 'theme') return;
        e.stopImmediatePropagation();
        const { data, origin, source } = e;
        const again = new MessageEvent('message', { data, origin });
        // Firefox takes no window of another site as a new event's source.
        Object.defineProperty(again, 'source', { value: source });
        setTimeout(() => dispatchEvent(again), 1000);
      };
      addEventListener('message', late, true);
      window.__origins = {};
      addEventListener('message', (e) => {
        if (e.data?.from) window.__origins[e.data.from] = e.data.origin;
      });
      window.__when = {};
      new MutationObserver(() => {
        const now = performance.timeOrigin + performance.now();
        const mode = document.documentElement.dataset.theme;
        if (mode) window.__when.themed ??= [mode, now];
        for (const f of document.querySelectorAll('figure.live'))
          window.__when[f.dataset.widget] ??= now;
      }).observe(document, { subtree: true, attributeFilter: ['data-theme', 'class'] });
    });
    await ctx.route(/^https:/, (route) => {
      const to = route.request().url();
      if (to === LIBRARY)
        return route.fulfill({ contentType: 'text/javascript', body: 'window.library = 1' });
      // A page that names its origin, and one that leads back to the paper's site.
      const script = to.includes('away.example')
        ? `location.replace('${origin}/landed.html')`
        : 'parent.postMessage({ from: location.href, origin: self.origin }, "*")';
      return route.fulfill({
        contentType: 'text/html',
        body: `<!doctype html><script>${script}</script>`,
      });
    });
    // It never finishes loading: its image is not answered.
    await ctx.route('**/landed.html', (route) =>
      route.fulfill({ contentType: 'text/html', body: '<!doctype html><img src="held.png">' }),
    );
    await ctx.route('**/held.png', () => {});
    const page = await ctx.newPage();
    // How often the reader's console gave each reason to refuse a page.
    const told = {};
    page.on('console', (m) => {
      const [, why] = m.text().split('Maleficium: widget one: embed-open refused: ');
      if (why) told[why] = (told[why] ?? 0) + 1;
    });
    await page.goto(url);
    const frames = {};
    for (const id of ['one', 'two', 'fixed', 'tall']) frames[id] = await widgetFrame(page, id);

    for (const [id, want] of Object.entries(LABELS)) {
      const seen = await until(async () => {
        const got = await frames[id].evaluate(async () => {
          await document.fonts.load('20px Sheet');
          const text = (name) => document.getElementById(name).textContent;
          return {
            label: text('label'),
            read: text('read'),
            image: document.querySelector('img').naturalWidth > 0,
            // Its one glyph is two ems wide.
            glyph: document.getElementById('mark').getBoundingClientRect().width,
          };
        });
        return got.read ? got : null;
      }, 10_000);
      check(
        `folders ${label}: ${id} shows its own option, a ../ image, a font and a data file`,
        seen?.label === want &&
          seen.read === 'name,score alpha,1' &&
          seen.image &&
          Math.abs(seen.glyph - 40) < 0.1,
        JSON.stringify(seen),
      );
    }

    const when = await page.evaluate(() => window.__when);
    const late = {};
    for (const [id, frame] of Object.entries(frames)) {
      const [mode, at] = (await frame.evaluate(() => window.__when.themed)) ?? [];
      if (mode !== 'dark' || !(at <= when[id])) late[id] = [mode, at, when[id]];
    }
    check(
      `folders ${label}: in dark mode every widget is dark before it is shown`,
      Object.keys(late).length === 0,
      JSON.stringify(late),
    );
    const dark = await look(frames.one);
    await page.click('.m-mode');
    const light = await until(async () => {
      const now = await look(frames.one);
      return now.mode === 'light' && now.drawn !== dark.drawn ? now : null;
    }, 5000);
    check(
      `folders ${label}: a widget drawn in script follows the mode`,
      [dark, light].every((l) => l && l.scheme === l.mode && l.drawn === l.token) &&
        dark.mode === 'dark',
      JSON.stringify([dark, light]),
    );

    const shape = (id) =>
      page.evaluate((id) => {
        const frame = document.querySelector(`figure[data-widget="${id}"] .frame`);
        return { sized: frame.classList.contains('sized'), height: frame.clientHeight };
      }, id);
    const fixed = await shape('fixed');
    check(
      `folders ${label}: a page of only fixed content goes live at its poster's shape, its script loaded`,
      !fixed.sized &&
        fixed.height > 100 &&
        (await frames.fixed.evaluate(() => window.library)) === 1,
      JSON.stringify(fixed),
    );
    const cap = 1400; // twice the window
    await until(async () => (await shape('tall')).height >= cap, 10_000);
    await sleep(500);
    const tall = await shape('tall');
    check(
      `folders ${label}: a page taller than its frame stops growing at the cap`,
      tall.height === cap,
      JSON.stringify(tall),
    );

    // Pages framed over a widget.
    const fig = page.locator('figure[data-widget="one"]');
    await fig.scrollIntoViewIfNeeded();
    const over = fig.locator('iframe.m-over');
    const gone = () => until(async () => (await over.count()) === 0, 5000);
    // Opens `url` and says the origin its page gave.
    const originOf = async (url) => {
      const state = await open(frames.one, url);
      if (state !== 'open') return state;
      return until(() => page.evaluate((from) => window.__origins[from], url), 10_000);
    };
    const first = await originOf(PLAYER);
    const at = await overRect(fig);
    check(
      `folders ${label}: a page opens over the widget where it asked, with its own origin`,
      first === 'https://player.example' && isRect(at, FULL),
      JSON.stringify([first, at]),
    );
    const move = (rect) =>
      frames.one.evaluate(
        (r) => parent.postMessage({ mfw: 1, type: 'embed-move', rect: r }, '*'),
        rect,
      );
    await move([20, 30, 100, 50]);
    const moved = await until(async () => {
      const rect = await overRect(fig);
      return isRect(rect, [20, 30, 100, 50]) ? rect : null;
    }, 5000);
    check(`folders ${label}: it moves`, !!moved, JSON.stringify(await overRect(fig)));
    await move([-5000, -5000, 1e9, 1e9]);
    await until(async () => (await over.boundingBox()).width > 1e4, 5000);
    const covered = await page.evaluate(() => {
      const box = document
        .querySelector('figure[data-widget="one"] .frame')
        .getBoundingClientRect();
      const at = (x, y) => document.elementFromPoint(x, y)?.classList.contains('m-over') ?? false;
      const x = box.x + box.width / 2;
      return [
        at(x, box.y + 20),
        at(x, box.y - 4),
        at(x, box.bottom + 4),
        at(box.x - 4, box.y + 20),
      ];
    });
    check(
      `folders ${label}: a rect of any size stays inside the widget's own box`,
      covered.join() === 'true,false,false,false',
      covered.join(),
    );
    check(
      `folders ${label}: a second page takes the first one's place, and closes`,
      (await open(frames.one, `${PLAYER}&next`)) === 'open' &&
        (await over.count()) === 1 &&
        (await ask(frames.one, { type: 'embed-close' })) === 'closed' &&
        (await over.count()) === 0,
    );
    const refused = {};
    for (const [url, rect] of [
      ['javascript:parent.document.title=1'],
      [`blob:${origin ?? 'https://player.example'}/x`],
      ['data:text/html,x'],
      ['http://player.example/'],
      ['/index.html'],
      [[PLAYER]],
      [PLAYER, [0, 0, 0, 10]],
      [PLAYER, [0, 0, '1px;', 10]],
      [PLAYER, null],
    ])
      refused[`${url} ${rect}`] = await open(frames.one, url, rect);
    check(
      `folders ${label}: only an https: address and a real rect open a page`,
      Object.values(refused).every((s) => s === 'refused') && (await over.count()) === 0,
      JSON.stringify(refused),
    );
    const reasons = {
      'the address is not a whole https:// address': 6,
      'the rect is not [x, y, width, height] with a size above 0': 3,
    };
    if (origin) {
      const own = [];
      for (const at of ['https://localhost/x', 'https://localhost:8443/x', 'https://localhost./x'])
        own.push(await open(frames.one, at));
      check(
        `folders ${label}: a page of the paper's own site is refused`,
        own.join() === 'refused,refused,refused' && (await over.count()) === 0,
        own.join(),
      );
      await frames.one.evaluate(() =>
        addEventListener('message', (e) => {
          if (e.data?.type === 'embed') window.lastState = e.data.state;
        }),
      );
      const away = await open(frames.one, 'https://away.example/');
      check(
        `folders ${label}: a page that leads back to the paper's site goes, loaded or not`,
        away === 'open' &&
          (await gone()) &&
          (await frames.one.evaluate(() => window.lastState)) === 'refused',
        away,
      );
      reasons["it is a page of this paper's own site"] = 3;
      reasons["the page led back to this paper's own site"] = 1;
    }
    check(
      `folders ${label}: the console gives the reason of each refusal`,
      JSON.stringify(told) === JSON.stringify(reasons),
      JSON.stringify(told),
    );
    await open(frames.one, PLAYER);
    await frames.one.evaluate((to) => void (location.href = to), PLAYER);
    check(`folders ${label}: a page goes with the widget that opened it`, await gone());
    await frames.two.evaluate(() =>
      parent.postMessage({ mfw: 1, type: 'blocked', address: 'https://x.example/' }, '*'),
    );
    await sleep(200);
    check(
      `folders ${label}: an exported page says nothing of blocked addresses`,
      (await page.locator('.m-widget-note').count()) === 0,
    );
    await ctx.close();
  }
  for (const site of sites) site.server.close();

  // The Article tab: nothing loads, and the figure says what would.
  const tab = await articleHost(join(foldersDir, 'article.html'));
  const ctx = await browser.newContext({ viewport: { width: 1000, height: 900 } });
  const arrived = [];
  await ctx.route(/^https:/, (route) => {
    arrived.push(route.request().url());
    return route.fulfill({ body: '' });
  });
  const page = await ctx.newPage();
  await page.goto(`${tab.origin}/`);
  const reader = await until(() =>
    frameOf(page, () => !!document.querySelector('figure[data-widget]')),
  );
  await widgetFrame(reader, 'fixed');
  const one = await widgetFrame(reader, 'one');
  const states = [await open(one, PLAYER), await open(one, 'https://other.example/')];
  // Only an address on the network has a host to name.
  await (
    await widgetFrame(reader, 'two')
  ).evaluate(() =>
    parent.postMessage({ mfw: 1, type: 'blocked', address: 'chrome-extension://x/y.js' }, '*'),
  );
  const notes = () =>
    reader.evaluate(() =>
      Object.fromEntries(
        [...document.querySelectorAll('figure[data-widget]')].map((f) => [
          f.dataset.widget,
          [...f.querySelectorAll('.m-widget-note')].map((n) => n.textContent),
        ]),
      ),
    );
  const line = (host) => [`Loads from ${host}. It works in the exported page.`];
  const want = {
    one: line('player.example'),
    two: [],
    fixed: line('cdn.example.org:8443'),
    tall: [],
  };
  const said = await until(async () => {
    const n = await notes();
    return JSON.stringify(n) === JSON.stringify(want) ? n : null;
  }, 5000);
  check(
    'folders Article tab: a blocked script and a refused page each leave one line naming the host',
    !!said &&
      states.join() === 'refused,refused' &&
      arrived.length === 0 &&
      (await one.evaluate(() => document.getElementById('label').textContent)) === LABELS.one,
    JSON.stringify([await notes(), states, arrived]),
  );
  await ctx.close();
  tab.server.close();
}

// ---- the network: open in an export, shut in the Article tab ----
// A widget tries fetch, an image, a script and then its own location against
// an https address the route below answers. All of them arrive from both
// exports. From the Article tab's page none does, whichever widget tries: its
// page is loaded from its own address in a sandbox="allow-scripts" frame, as
// ArticleView does.
{
  const OUT = 'https://out.example';
  const article = await articleHost(articleFile);
  // What the page heard back from each try but the last, which unloads it.
  const tryAll = (out) => {
    const heard = (el, src) =>
      new Promise((done) => {
        el.onload = () => done('loaded');
        el.onerror = () => done('blocked');
        el.src = src;
        document.body.append(el);
      });
    return Promise.all([
      fetch(`${out}/fetch`).then(
        () => 'loaded',
        () => 'blocked',
      ),
      heard(document.createElement('img'), `${out}/image`),
      heard(document.createElement('script'), `${out}/script`),
    ]).then((said) => {
      setTimeout(() => (location.href = `${out}/location`), 50);
      return said;
    });
  };
  const PNG = Buffer.from(
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFBQIAX8jx0gAAAABJRU5ErkJggg==',
    'base64',
  );
  const answers = {
    '/fetch': ['text/plain', 'x'],
    '/image': ['image/png', PNG],
    '/script': ['text/javascript', ''],
    '/location': ['text/html', '<!doctype html>'],
  };
  for (const [label, url, tried, open] of [
    ['single-file', `${single.origin}/`, ['fig-demo'], true],
    ['folder', `${folder.origin}/`, ['fig-demo'], true],
    ['Article tab', `${article.origin}/`, ids, false],
  ]) {
    const ctx = await browser.newContext({ viewport: { width: 1000, height: 900 } });
    const arrived = [];
    await ctx.route(`${OUT}/**`, (route) => {
      const path = new URL(route.request().url()).pathname;
      arrived.push(path);
      const [contentType, body] = answers[path];
      return route.fulfill({
        contentType,
        body,
        headers: { 'access-control-allow-origin': '*' },
      });
    });
    const page = await ctx.newPage();
    await page.goto(url);
    const reader = await until(() =>
      frameOf(page, () => !!document.querySelector('figure[data-widget]')),
    );
    for (const id of tried) {
      const fig = reader.locator(`figure[data-widget="${id}"]`);
      await fig.scrollIntoViewIfNeeded();
      const ready = await until(async () => (await fig.getAttribute('data-state')) === 'ready');
      const frame = await (await fig.locator('iframe').elementHandle()).contentFrame();
      const said = await frame.evaluate(tryAll, OUT);
      if (open) await until(() => arrived.includes('/location'), 10_000);
      else await sleep(1000);
      check(
        `${label}: ${id} runs, and ${open ? 'reaches' : 'cannot reach'} the network four ways`,
        !!ready &&
          said.every((s) => s === (open ? 'loaded' : 'blocked')) &&
          arrived.sort().join() === (open ? Object.keys(answers).sort().join() : ''),
        JSON.stringify([ready, said, arrived]),
      );
    }
    await ctx.close();
  }
  article.server.close();
}

// ---- a folder's files opened at their own addresses ----
// A widget may open any of them on a click, as a page of its own.
{
  const page = await browser.newPage();
  const widgetPage = `${folder.origin}/widgets/demo/index.html`;
  // A widget page's first script shows the page in a sandboxed frame of the
  // same address instead, so the widget has no origin there either.
  await page.goto(widgetPage);
  const shown = await until(() =>
    frameOf(page, () => self !== top && document.body?.innerText.includes('demo widget')),
  );
  const origin = await shown?.evaluate(() => self.origin);
  const outer = await page.evaluate(() => ({
    text: document.body.innerText.trim(),
    sandbox: document.querySelector('iframe')?.getAttribute('sandbox'),
  }));
  check(
    'a widget page at its own address runs with origin null, and nothing of it outside its frame',
    origin === 'null' && outer.text === '' && outer.sandbox === SANDBOX,
    JSON.stringify([origin, outer]),
  );
  // A host whose policy refuses the first script's write.
  await page.route(widgetPage, async (route) => {
    const response = await route.fetch();
    const headers = {
      ...response.headers(),
      'content-security-policy': "require-trusted-types-for 'script'",
    };
    await route.fulfill({ response, headers });
  });
  // The page stops itself, so its load event may never come.
  await page.goto(widgetPage, { waitUntil: 'commit' });
  await sleep(500);
  const stopped = await page.evaluate(() => ({
    frames: document.querySelectorAll('iframe').length,
    text: document.documentElement.textContent.includes('demo widget'),
  }));
  check(
    'a widget page whose first script the host blocks shows nothing',
    stopped.frames === 0 && !stopped.text,
    JSON.stringify(stopped),
  );
  await page.close();
}
{
  // The chart's second source is a web page that asks its host for /ran.
  const ctx = await browser.newContext({ viewport: { width: 1000, height: 900 } });
  const source = Object.values(
    manifestOf(readFileSync(join(folderDir, 'index.html'), 'utf8')).assets,
  ).find((a) => a.source === 'data/page.html');
  const ran = () => folder.requests.filter((p) => p === '/ran').length;
  await ctx.route(`${folder.origin}/control`, (route) =>
    route.fulfill({ contentType: 'text/html', body: readFileSync(join(folderDir, source.path)) }),
  );
  const page = await ctx.newPage();
  await page.goto(`${folder.origin}/`);
  const fig = page.locator('figure[data-widget="fig-demo"]');
  await fig.scrollIntoViewIfNeeded();
  await until(async () => (await fig.getAttribute('data-state')) === 'ready');
  const frame = await (await fig.locator('iframe').elementHandle()).contentFrame();
  // One click in the widget opens `path` as a page of its own.
  const click = async (path) => {
    await frame.evaluate((url) => {
      document.onclick = () => window.open(url);
    }, `${folder.origin}/${path}`);
    await frame.locator('p').click();
  };
  await click(source.path);
  await until(() => folder.requests.includes(`/${source.path}`), 5000);
  await sleep(1000);
  const asSource = ran();
  await click('control');
  await until(() => ran() > asSource, 5000);
  check(
    'a web page among the sources does not run when a widget opens it, and would as a web page',
    folder.requests.includes(`/${source.path}`) && asSource === 0 && ran() === 1,
    JSON.stringify([source, asSource, ran()]),
  );
  await ctx.close();
}

await browser.close();
single.server.close();
folder.server.close();
finish('READER RUN');
