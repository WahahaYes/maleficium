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
// With --folders it reads the folders paper's exports in dark mode, the folder
// one from file:// too, and its Article tab page (see "folder widgets").
import { existsSync, readFileSync, statSync } from 'node:fs';
import { createServer } from 'node:http';
import { extname, join, normalize } from 'node:path';
import { pathToFileURL } from 'node:url';
import { arg, check, cspContext, finish, launch, sleep, until, violations } from './browser.mjs';

const singleFile = arg('--single');
const folderDir = arg('--folder');
const foldersDir = arg('--folders');
const articleFile = arg('--article');
const browser = await launch(
  'e2e/reader-run.mjs --single <file.html> --folder <dir> --article <file.html>',
  ['--single', '--folder', '--article'],
);

const MIME = {
  '.html': 'text/html',
  '.json': 'application/json',
  '.pdf': 'application/pdf',
  '.png': 'image/png',
  '.jpg': 'image/jpeg',
  '.css': 'text/css',
};

// The sandbox of a page framed over a widget, before its own two, and of every
// widget's frame in an export.
const SANDBOX =
  'allow-scripts allow-popups allow-popups-to-escape-sandbox allow-downloads allow-forms allow-modals';
const WIDGET_SANDBOX = `${SANDBOX} allow-pointer-lock`;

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
// before <main>; `inline` and `margin` as a paper with its contents there (the
// nav already sits after the abstract, where the exporter puts both lists), and
// `margin-full` with a full measure too.
const contentsAt = (place) => (html) =>
  html.replace('<body class="m-reader"', `$& data-contents="${place}"`);
const pages = {
  '/': (html) => html,
  '/index.html': (html) => html,
  '/inline.html': contentsAt('inline'),
  '/margin.html': contentsAt('margin'),
  '/margin-full.html': contentsAt('margin" data-measure="full'),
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
// The widgets of a bundle's page: each figure's id and its folder's page, from
// the bundle's root.
const widgetsOf = (html) =>
  Object.fromEntries(
    [...html.matchAll(/ data-widget="([^"]*)" data-folder="([^"]*)"/g)].map(([, id, folder]) => [
      id,
      `/${folder}/index.html`,
    ]),
  );
const pageFor = widgetsOf(readFileSync(join(folderDir, 'index.html'), 'utf8'));
const ids = Object.keys(pageFor);
check(
  'both bundles have the same widgets in the same order',
  JSON.stringify(widgetsOf(singleHtml)) === JSON.stringify(pageFor) && ids.length > 0,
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
// Clicks the middle of `spot` with the mouse. The reader scrolls smoothly: the
// point is taken once the spot is still.
const clickOn = async (page, spot) => {
  await spot.scrollIntoViewIfNeeded();
  let box = null;
  await until(async () => {
    const last = box?.y;
    box = await spot.boundingBox();
    return box.y === last;
  });
  await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
};
const isRect = (rect, want) => !!rect && rect.every((v, i) => Math.abs(v - want[i]) < 1);

// What a loaded reader looks like, read from its live DOM.
const inspect = (page) =>
  page.evaluate(() => {
    const figs = [...document.querySelectorAll('figure[data-widget]')];
    return {
      order: figs.map((f) => f.dataset.widget),
      background: getComputedStyle(document.body).backgroundColor,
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
          background: getComputedStyle(f.querySelector('.frame')).backgroundColor,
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
          id: f.dataset.widget,
          placeholder: i.matches('div.m-no-poster') && i.textContent === 'Interactive figure',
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
  const ctx = await cspContext(browser, { viewport: { width: 900, height: 400 } });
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
    s.frames.every((f) => f.sandbox === WIDGET_SANDBOX) && !s.anyUnsafeFrame,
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
    `${label}: each poster is contained at the widget's aspect ratio; fig-demo has a placeholder box`,
    s.posters.every(
      (p) =>
        p.placeholder === (p.id === 'fig-demo') &&
        (p.placeholder || p.fit === 'contain') &&
        /^[\d.]+ \/ [\d.]+$/.test(p.ar),
    ),
    JSON.stringify(s.posters),
  );
  check(
    `${label}: each poster carries its alt text, which no caption repeats; fig-no-alt gave none`,
    s.frames.every((f) =>
      f.id === 'fig-no-alt' ? f.alt === '' : f.alt.trim().length > 0 && !f.caption.includes(f.alt),
    ),
    JSON.stringify(s.frames.map((f) => [f.alt, f.caption])),
  );
  check(
    `${label}: every widget's frame has the page's background`,
    s.frames.length > 0 && s.frames.every((f) => f.background === s.background),
    JSON.stringify([s.background, s.frames.map((f) => f.background)]),
  );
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
const FOLDER_CSP = constant('FOLDER_READER_POLICY');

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
    (p) => p === '/' || p === '/favicon.ico' || /^\/(widgets|figures)\//.test(p),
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

// ---- a paper whose contents sit in the text, or in the margin ----
// In a window with room beside the text, inline keeps the list in the text,
// open, and margin hangs it left of the text, which stays centered. Text of a
// full measure leaves no margin, so there the list stays in the text.
for (const [label, origin] of [
  ['folder', folder.origin],
  ['single-file', single.origin],
]) {
  const ctx = await browser.newContext({ viewport: { width: 1400, height: 900 } });
  const layout = async (place) => {
    const page = await ctx.newPage();
    await page.goto(`${origin}/${place}.html`);
    await until(() => page.locator('.m-contents ol').isVisible(), 10_000);
    const seen = await page.evaluate(() => {
      const box = (e) => e.getBoundingClientRect();
      const nav = document.querySelector('.m-contents');
      const list = box(nav);
      const text = box(document.querySelector('main section'));
      return {
        open: box(nav.querySelector('ol')).height > 0,
        toggle: !!nav.querySelector('button'),
        above: list.bottom <= text.top,
        left: list.right <= text.left,
        offCentre: Math.abs(text.left + text.right - document.documentElement.clientWidth) / 2,
      };
    });
    await page.close();
    return seen;
  };
  const inline = await layout('inline');
  check(
    `${label}: contents inline: in a wide window the list stays in the text, open, with no toggle`,
    inline.open && !inline.toggle && inline.above && !inline.left,
    JSON.stringify(inline),
  );
  const margin = await layout('margin');
  check(
    `${label}: contents margin: in a wide window the list hangs left of the centered text, open`,
    margin.open && !margin.above && margin.left && margin.offCentre < 2,
    JSON.stringify(margin),
  );
  const full = await layout('margin-full');
  check(
    `${label}: contents margin with a full measure: the list stays in the text, open`,
    full.open && full.above && !full.left,
    JSON.stringify(full),
  );
  await ctx.close();
}

// ---- a widget among others, and in print ----
// A real click at a point of the page reaches the live widget drawn there.
// A sibling frame posting a forged theme to every frame reaches none of them:
// a widget takes its theme from the reader alone. In print each live widget
// gives its place back to its poster.
{
  const { ctx, page } = await opened(`${single.origin}/`, {
    colorScheme: 'light',
    viewport: { width: 900, height: 900 },
  });
  check('siblings: every widget is live', !!(await liveAll(page, ids)));
  const sheet = await (
    await page.locator('figure[data-widget="fig-above"] iframe').elementHandle()
  ).contentFrame();
  const mark = sheet.locator('#mark');
  await clickOn(page, mark);
  const clicked = await until(async () => (await mark.textContent()) === 'A clicked', 5000);
  check('a mouse click on a live widget reaches it', !!clicked, await mark.textContent());
  // The colour the widget drew, and its theme's.
  const look = () =>
    sheet.evaluate(() => {
      const root = document.documentElement;
      const drawn = document.querySelector('canvas').getContext('2d').getImageData(5, 5, 1, 1).data;
      return [
        root.dataset.theme,
        getComputedStyle(root).getPropertyValue('--m-color-text'),
        ...drawn,
      ].join();
    });
  await sheet.evaluate(() => {
    window.forged = 0;
    addEventListener('message', (e) => {
      if (e.source !== parent && e.data?.type === 'theme') window.forged++;
    });
  });
  const before = await look();
  await page.evaluate(() => {
    const f = document.createElement('iframe');
    f.setAttribute('sandbox', 'allow-scripts');
    f.srcdoc =
      `<script>
      for (let i = 0; i < parent.frames.length; i++) {
        const tokens = { '--m-color-text': '#ff00ff' };
        parent.frames[i].postMessage({ mfw: 1, type: 'theme', mode: 'dark', tokens }, '*');
      }
    <` + '/script>';
    document.body.append(f);
  });
  const heard = await until(() => sheet.evaluate(() => window.forged), 5000);
  const after = await look();
  check(
    "siblings: a sibling's forged theme arrives and changes nothing",
    heard === 1 && after === before && before.startsWith('light,'),
    JSON.stringify([heard, before, after]),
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
    'print shows every poster and no live view',
    printed.some(([live]) => live) && printed.every(([, poster, frame]) => poster && !frame),
    JSON.stringify(printed),
  );
  await ctx.close();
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
    !(await readsParent(WIDGET_SANDBOX)),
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
    // The widget asks on a click, as a play button does.
    await frames.one.evaluate(
      (m) => addEventListener('click', () => parent.postMessage(m, '*'), { once: true }),
      { mfw: 1, type: 'embed-open', url: PLAYER, rect: FULL },
    );
    await clickOn(page, frames.one.locator('#mark'));
    const first = await until(
      () => page.evaluate((from) => window.__origins[from], PLAYER),
      10_000,
    );
    const at = await overRect(fig);
    check(
      `folders ${label}: a page opens over the widget where it asked, with its own origin`,
      first === 'https://player.example' && isRect(at, FULL),
      JSON.stringify([first, at]),
    );
    const framed = await page.evaluate(() => {
      const over = document.querySelector('iframe.m-over');
      return {
        focused: !!over && document.activeElement === over,
        sandbox: over?.getAttribute('sandbox'),
        referrer: over?.getAttribute('referrerpolicy'),
      };
    });
    check(
      `folders ${label}: a page opened by a click has the keyboard, its sandbox and its referrer policy`,
      framed.focused &&
        framed.sandbox === `${SANDBOX} allow-same-origin allow-presentation` &&
        framed.referrer === 'strict-origin-when-cross-origin',
      JSON.stringify(framed),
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
  const wasm = await one.evaluate(() =>
    WebAssembly.compile(new Uint8Array([0, 97, 115, 109, 1, 0, 0, 0])).then(() => 'ran', String),
  );
  check('folders Article tab: a widget runs WebAssembly', wasm === 'ran', wasm);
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

// ---- a widget that saves a file ----
// A click on a link to a data: or a blob: address saves the file, and the
// widget runs on. No page at such an address has the paper's origin. One that a
// widget puts in its own frame or in one inside it has none, and neither has a
// data: page that a page framed over the widget goes to; a blob: page there has
// its own site's.
for (const [label, origin] of [
  ['single-file', single.origin],
  ['folder', folder.origin],
]) {
  const { ctx, page } = await opened('about:blank');
  await ctx.addInitScript(() => {
    window.__origins = [];
    addEventListener('message', (e) => {
      if (e.data?.says) window.__origins.push(`${e.data.says} ${e.data.origin}`);
    });
  });
  const says = (what) =>
    `<script>top.postMessage({ says: '${what}', origin: self.origin }, '*')</script>`;
  const addresses = (what) => ({
    data: `'data:text/html,' + ${JSON.stringify(encodeURIComponent(says(`${what} data`)))}`,
    blob: `URL.createObjectURL(new Blob([decodeURIComponent(${JSON.stringify(encodeURIComponent(says(`${what} blob`)))})], { type: 'text/html' }))`,
  });
  await ctx.route('https://over.example/*', (route) => {
    const kind = new URL(route.request().url()).pathname.slice(1);
    return route.fulfill({
      contentType: 'text/html',
      body: `<!doctype html><script>location.href = ${addresses('over')[kind]}</script>`,
    });
  });
  await page.goto(`${origin}/`);
  const fig = page.locator('figure[data-widget="fig-demo"]');
  await fig.scrollIntoViewIfNeeded();
  const live = () => fig.evaluate((f) => f.classList.contains('live'));
  const widget = async () => {
    await until(live, 10_000);
    return (await fig.locator('iframe').first().elementHandle()).contentFrame();
  };
  const saved = {};
  for (const [kind, href] of [
    ['data', `'data:text/csv,a,b'`],
    ['blob', `URL.createObjectURL(new Blob(['a,b'], { type: 'text/csv' }))`],
  ]) {
    const frame = await widget();
    await frame.evaluate(
      `document.body.innerHTML = '<a download="${kind}.csv">save</a>';
       void (document.querySelector('a').href = ${href})`,
    );
    const download = page.waitForEvent('download', { timeout: 5000 }).catch(() => null);
    await clickOn(page, frame.locator('a'));
    const path = await (await download)?.path();
    saved[kind] = [path && readFileSync(path, 'utf8'), await live()];
  }
  check(
    `${label}: a data: and a blob: download each save their file, and the widget runs on`,
    JSON.stringify(saved) === JSON.stringify({ data: ['a,b', true], blob: ['a,b', true] }),
    JSON.stringify(saved),
  );
  const seen = [];
  for (const kind of ['data', 'blob']) {
    await page.goto(`${origin}/`);
    await fig.scrollIntoViewIfNeeded();
    const frame = await widget();
    const steps = {
      over: `parent.postMessage({ mfw: 1, type: 'embed-open', url: 'https://over.example/${kind}', rect: [0, 0, 200, 100] }, '*')`,
      inside: `document.body.append(document.createElement('iframe'));
        document.querySelector('iframe').src = ${addresses('inside')[kind]}`,
      // Last: the widget goes with it.
      own: `setTimeout(() => { location.href = ${addresses('own')[kind]} }, 50)`,
    };
    for (const [what, step] of Object.entries(steps)) {
      await frame.evaluate(`{ ${step} }; 0`);
      const origins = () => page.evaluate(() => window.__origins);
      await until(async () => (await origins()).some((o) => o.startsWith(what)), 5000);
    }
    seen.push(...(await page.evaluate(() => window.__origins)));
  }
  check(
    `${label}: no data: or blob: page has the site's origin`,
    seen.join() ===
      ['data', 'blob']
        .flatMap((kind) => [
          `over ${kind} ${kind === 'data' ? 'null' : 'https://over.example'}`,
          `inside ${kind} null`,
          `own ${kind} null`,
        ])
        .join(),
    seen.join(),
  );
  await ctx.close();
}

// ---- the whole screen and the pointer ----
// On a click a widget of an export fills the screen, and its figure has its
// height back after; a click also gives it the pointer. In the Article tab
// neither works. What the browser gives no plain page here is left out:
// WebKit's pointer needs a window with focus.
{
  const article = await articleHost(articleFile);
  const ctx = await browser.newContext({ viewport: { width: 900, height: 700 } });
  const page = await ctx.newPage();
  // Whether a click in `frame` got it; the drawing fills its frame.
  const ask = async (frame, what) => {
    await frame.evaluate((what) => {
      document.body.style.margin = 0;
      document.body.innerHTML = '<canvas style="display:block;width:100%;height:100vh"></canvas>';
      const canvas = document.querySelector('canvas');
      window.got = null;
      for (const end of ['change', 'error'])
        document.addEventListener(
          what + end,
          () => (window.got ??= !!(document.fullscreenElement ?? document.pointerLockElement)),
        );
      canvas.onclick = () =>
        (what === 'fullscreen'
          ? document.documentElement.requestFullscreen()
          : canvas.requestPointerLock()
        )?.catch(() => (window.got ??= false));
    }, what);
    await clickOn(page, frame.locator('canvas'));
    await until(() => frame.evaluate(() => window.got !== null), 5000);
    return frame.evaluate(() => window.got);
  };
  for (const what of ['fullscreen', 'pointerlock']) {
    await page.goto('about:blank');
    const plain = await ask(page, what);
    if (!plain) {
      console.log(
        `SKIPPED: ${browser.browserType().name()}: the ${what} checks: a plain page does not get it (${plain})`,
      );
      continue;
    }
    for (const [label, url, want] of [
      ['single-file', `${single.origin}/`, true],
      ['folder', `${folder.origin}/`, true],
      ['Article tab', `${article.origin}/`, false],
    ]) {
      await page.goto(url);
      const reader = await until(() =>
        frameOf(page, () => !!document.querySelector('figure[data-widget]')),
      );
      const fig = reader.locator('figure[data-widget="fig-demo"]');
      await fig.scrollIntoViewIfNeeded();
      await until(async () => (await fig.getAttribute('data-state')) === 'ready');
      const frame = await (await fig.locator('iframe').elementHandle()).contentFrame();
      const height = () => fig.locator('.frame').evaluate((f) => f.offsetHeight);
      const before = await height();
      await reader.evaluate(() => {
        window.__tallest = 0;
        addEventListener('message', (e) => {
          if (e.data?.type === 'size') window.__tallest = Math.max(window.__tallest, e.data.height);
        });
      });
      const got = await ask(frame, what);
      let after = before;
      if (got && what === 'fullscreen') {
        // The reader has heard how tall the widget is on the whole screen.
        await until(() => reader.evaluate((h) => window.__tallest > h, before), 5000);
        await frame.evaluate(() => document.exitFullscreen());
        await until(() => frame.evaluate(() => !document.fullscreenElement), 5000);
        await until(async () => (await height()) <= before, 5000);
        after = await height();
      }
      check(
        `${label}: a widget ${want ? 'gets' : 'does not get'} ${what}`,
        got === want && after <= before,
        JSON.stringify([got, before, after]),
      );
    }
  }
  await ctx.close();
  article.server.close();
}

// ---- a widget's page opened at its own address ----
// A widget may open it on a click, as a page of its own.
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
    origin === 'null' && outer.text === '' && outer.sandbox === WIDGET_SANDBOX,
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
await browser.close();
single.server.close();
folder.server.close();
finish('READER RUN');
