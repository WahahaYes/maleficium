// Article frame check: the in-app Article tab's frame under the app window's
// real CSP (src-tauri/tauri.conf.json, app.security.csp). A host page served
// with that policy loads a single-file export, the page the tab shows but for
// its PDF link, into a frame with ArticleView's sandbox, from its own URL (the
// maleficium-article scheme, here its Windows
// http://maleficium-article.localhost form). Every widget figure must run
// live, with no CSP violation. A widget there reaches the network and goes
// fullscreen, and neither it nor the article has an origin (src/lib/article.ts
// says what that is for). The control loads the same bytes as srcdoc, which
// inherits the window's policy: the reader's inline script is refused and
// nothing mounts. If the control ever mounts, this check no longer proves why
// the frame needs its own URL.
//
//   node e2e/article-frame-run.mjs --single <file.html> [--browser chromium|firefox|webkit]
//
// make test-papers exports the playground paper (tests/papers.rs) and calls this with it.
import { readFileSync } from 'node:fs';
import { arg, check, finish, launch, sleep, until } from './browser.mjs';

const browser = await launch('e2e/article-frame-run.mjs --single <file.html>', ['--single']);
const html = readFileSync(arg('--single'), 'utf8');
const source = (path) => readFileSync(new URL(`../${path}`, import.meta.url), 'utf8');
const sandbox = /ARTICLE_SANDBOX =\s*'([^']*)'/.exec(source('src/lib/article.ts'))[1];
check(
  'ArticleView gives its frame ARTICLE_SANDBOX',
  source('src/components/ArticleView.tsx').includes('sandbox={ARTICLE_SANDBOX}'),
);
const conf = JSON.parse(source('src-tauri/tauri.conf.json'));
const csp = Object.entries(conf.app.security.csp)
  .map(([k, v]) => `${k} ${v}`)
  .join('; ');

const APP = 'http://app.localhost';
const ARTICLE = 'http://maleficium-article.localhost';
const OUT = 'https://out.example';
// The host script is external: the window policy refuses inline scripts.
const HOST_JS = `
  var f = document.createElement('iframe');
  f.setAttribute('sandbox', '${sandbox}');
  f.setAttribute('allowfullscreen', '');
  f.setAttribute('referrerpolicy', 'no-referrer');
  f.style.cssText = 'width:1000px;height:4000px;border:0';
  window.mount = function (how, v) { if (how === 'src') f.src = v; else f.srcdoc = v; };
  document.body.appendChild(f);`;

// What a widget got: three requests to another site, and the whole screen on a click.
async function tried(widget) {
  const loaded = await widget.evaluate((out) => {
    const el = (tag) =>
      new Promise((done) => {
        const e = document.createElement(tag);
        e.onload = () => done(true);
        e.onerror = () => done(false);
        e.src = `${out}/${tag}`;
        document.body.append(e);
      });
    const fetched = fetch(`${out}/fetch`).then(
      () => true,
      () => false,
    );
    return Promise.all([fetched, el('img'), el('script')]);
  }, OUT);
  await widget.evaluate(() => {
    // A fixed height: the frame grows with its content, so a height of the frame's would never settle.
    document.body.innerHTML = '<button style="width:100%;height:200px">whole screen</button>';
    document.querySelector('button').onclick = () => document.documentElement.requestFullscreen();
  });
  await widget.locator('button').click();
  const full = await until(() => widget.evaluate(() => !!document.fullscreenElement), 5000);
  return { loaded, full: !!full };
}

/**
 * Mounts the reader page as `how` ('src' | 'srcdoc'); returns figure states and violations, and
 * from its own url each frame's origin and what a widget got.
 */
async function run(how) {
  const ctx = await browser.newContext({ viewport: { width: 1000, height: 760 } });
  const violations = [];
  ctx.on('console', (m) => {
    if (/content security policy|refused to/i.test(m.text()))
      violations.push(m.text().slice(0, 200));
  });
  await ctx.route(`${APP}/**`, (r) => {
    const path = new URL(r.request().url()).pathname;
    if (path === '/host.js')
      return r.fulfill({ status: 200, contentType: 'text/javascript', body: HOST_JS });
    return r.fulfill({
      status: 200,
      contentType: 'text/html',
      headers: { 'content-security-policy': csp },
      body: '<!doctype html><meta charset="utf-8"><body style="margin:0"><script src="/host.js"></script>',
    });
  });
  await ctx.route(`${ARTICLE}/**`, (r) =>
    r.fulfill({
      status: 200,
      contentType: 'text/html; charset=utf-8',
      headers: { 'cache-control': 'no-store' },
      body: html,
    }),
  );
  await ctx.route(`${OUT}/**`, (r) => {
    const [contentType, body] = r.request().url().endsWith('/img')
      ? ['image/svg+xml', '<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>']
      : ['text/javascript', ''];
    return r.fulfill({ contentType, body, headers: { 'access-control-allow-origin': '*' } });
  });
  await ctx.addInitScript(() => {
    document.addEventListener('securitypolicyviolation', (e) => {
      console.log(`Content Security Policy: ${e.violatedDirective} ${e.blockedURI}`);
    });
  });
  const page = await ctx.newPage();
  await page.goto(`${APP}/`);
  await page.evaluate(
    ([how, v]) => window.mount(how, v),
    [how, how === 'src' ? `${ARTICLE}/0123456789abcdef0123456789abcdef` : html],
  );
  // The reader frame is the one holding the figures. Widgets mount lazily,
  // as they come near the screen, so each figure is scrolled into view.
  let states = [];
  for (let i = 0; i < 40; i++) {
    await sleep(250);
    for (const f of page.frames()) {
      if (f === page.mainFrame()) continue;
      const s = await f
        .evaluate(() =>
          Array.from(document.querySelectorAll('figure[data-widget]')).map((x) => [
            x.id,
            x.getAttribute('data-state'),
          ]),
        )
        .catch(() => []);
      if (s.length) states = s;
      const next = s.findIndex(([, st]) => st === 'deferred');
      if (next >= 0) {
        await f
          .locator('figure[data-widget]')
          .nth(next)
          .scrollIntoViewIfNeeded()
          .catch(() => {});
      }
    }
    const settled =
      states.length && states.every(([, st]) => st && st !== 'loading' && st !== 'deferred');
    if (settled || (how === 'srcdoc' && i >= 12)) break;
  }
  const seen = { states, violations: [...violations] };
  if (how === 'src') {
    const [article] = page.mainFrame().childFrames();
    const widgets = article.childFrames();
    seen.origins = await Promise.all([article, ...widgets].map((f) => f.evaluate(() => origin)));
    seen.widget = await tried(widgets[0]);
  }
  await ctx.close();
  return seen;
}

const url = await run('src');
check('the reader page has widget figures', url.states.length > 0, 'no figure[data-widget] found');
check(
  'every widget runs live in a frame loaded from its own url',
  url.states.length > 0 && url.states.every(([, st]) => st === 'ready'),
  JSON.stringify(url.states),
);
check('no csp violation from its own url', url.violations.length === 0, url.violations.join(' | '));
check(
  'neither the article nor a widget has an origin',
  url.origins.length > url.states.length && url.origins.every((o) => o === 'null'),
  url.origins.join(),
);
check(
  'a widget reaches the network and goes fullscreen',
  url.widget.loaded.every(Boolean) && url.widget.full,
  JSON.stringify(url.widget),
);

const doc = await run('srcdoc');
check(
  'control: as srcdoc the window policy stops the reader script',
  doc.states.length > 0 && doc.states.every(([, st]) => !st) && doc.violations.length > 0,
  `${JSON.stringify(doc.states)} ${doc.violations.length} violations`,
);

await browser.close();
finish('ARTICLE FRAME RUN');
