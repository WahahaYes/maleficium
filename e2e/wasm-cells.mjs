// WASM reader cells: the wasm paper's single-file bundle, one custom runtime
// that compiles WebAssembly (wasm-sum@1) and one plain control (heatmap@1),
// both under the one widget policy with 'wasm-unsafe-eval', in one engine:
//
//   node e2e/wasm-cells.mjs --proof <single.html> --browser chromium|firefox|webkit
//
// make test-papers exports it (tests/papers.rs) and runs this in all three
// engines. Needs a browser for playwright-core (npx playwright-core install ...).
//
// Cells: the WASM widget reaches live with its poster replaced, the control
// reaches live, both documents carry the token, the reader breaks no CSP
// directive, and only the bundle itself is requested. The gating probe then
// serves the same page with the token stripped everywhere: the WASM widget
// must error while the control still runs.
import { readFileSync } from 'node:fs';
import { createServer } from 'node:http';
import {
  arg,
  check,
  cspContext,
  engineName,
  finish,
  launch,
  manifestOf,
  until,
  violations,
} from './browser.mjs';

const browser = await launch('e2e/wasm-cells.mjs --proof <proof.html>', ['--proof']);
const proofHtml = readFileSync(arg('--proof'), 'utf8');
const manifest = manifestOf(proofHtml);
const wasmW = manifest.widgets.find((w) => w.runtime === 'wasm-sum@1') ?? {};
const plainW = manifest.widgets.find((w) => w.runtime === 'heatmap@1') ?? {};
check(
  'wasm proof: the manifest names the WASM and the control runtimes',
  !!wasmW.id && !!plainW.id,
  manifest.widgets.map((w) => `${w.id}:${w.runtime ?? w.type}`).join(','),
);

// The same page with the token stripped everywhere (the reader page
// inherits down into srcdoc widgets, so both layers must drop it).
const stripToken = (html) => html.replaceAll(" 'wasm-unsafe-eval'", '');
const noTokenHtml = stripToken(proofHtml);
const tokenCount = (h) => (h.match(/wasm-unsafe-eval/g) ?? []).length;
check(
  'gating probe: the proof carries the token and the stripped page none',
  tokenCount(proofHtml) >= 2 && tokenCount(noTokenHtml) === 0,
  `${tokenCount(proofHtml)} -> ${tokenCount(noTokenHtml)}`,
);

function host(variants) {
  const requests = [];
  const server = createServer((req, res) => {
    const url = new URL(req.url, 'http://x');
    requests.push(url.pathname);
    const body = variants[url.pathname];
    if (body === undefined) {
      res.statusCode = 404;
      res.end();
      return;
    }
    res.setHeader('content-type', 'text/html');
    res.end(body);
  });
  return new Promise((r) =>
    server.listen(0, '127.0.0.1', () =>
      r({ server, requests, origin: `http://127.0.0.1:${server.address().port}` }),
    ),
  );
}

const folded = await host({ '/': proofHtml, '/notoken.html': noTokenHtml });

const inspect = (page) =>
  page.evaluate(
    ([wasmId, plainId]) => {
      const fig = (id) => document.querySelector(`figure[data-widget="${id}"]`);
      const state = (f) => ({
        live: f?.classList.contains('live') ?? null,
        state: f?.dataset.state ?? null,
        sandbox: f?.querySelector(':scope iframe')?.getAttribute('sandbox') ?? null,
        posterShown:
          f == null ? null : getComputedStyle(f.querySelector('.poster')).display !== 'none',
        note: f?.querySelector('.m-widget-note')?.textContent?.trim() ?? null,
      });
      const island = JSON.parse(document.getElementById('mfw-widgets').textContent);
      return {
        wasm: state(fig(wasmId)),
        plain: state(fig(plainId)),
        settled: [wasmId, plainId].every((id) => {
          const f = fig(id);
          return f && (f.classList.contains('live') || f.dataset.state === 'error');
        }),
        wasmToken: island[wasmId].includes('wasm-unsafe-eval'),
        plainToken: island[plainId].includes('wasm-unsafe-eval'),
        csp: document.querySelector('meta[http-equiv="Content-Security-Policy"]')?.content,
      };
    },
    [wasmW.id, plainW.id],
  );

async function load(path) {
  const ctx = await cspContext(browser);
  const page = await ctx.newPage();
  await page.goto(`${folded.origin}${path}`);
  // Widgets mount lazily, as they come near the screen: bring each in view.
  const figs = page.locator('figure[data-widget]');
  for (let i = 0; i < (await figs.count()); i++) {
    const f = figs.nth(i);
    await f.scrollIntoViewIfNeeded();
    await until(async () => (await f.getAttribute('data-state')) !== 'deferred', 10_000);
  }
  const s = await until(async () => {
    const v = await inspect(page);
    return v.settled ? v : null;
  });
  return { ctx, s: s ?? (await inspect(page)), broken: await violations(page) };
}

// ---- the WASM widget and its control, as shipped ----
{
  const { ctx, s, broken } = await load('/');
  check('wasm proof: the page settles with both widgets decided', !!s?.settled, JSON.stringify(s));
  check(
    'wasm proof: the WASM runtime mounts live, sandboxed exactly allow-scripts',
    s?.wasm.live === true && s?.wasm.sandbox === 'allow-scripts' && s?.wasm.posterShown === false,
    JSON.stringify(s?.wasm),
  );
  check(
    'wasm proof: the control mounts live with its poster replaced',
    s?.plain.live === true && s?.plain.posterShown === false,
    JSON.stringify(s?.plain),
  );
  check(
    'wasm proof: both documents carry the token',
    s?.wasmToken === true && s?.plainToken === true,
    `wasm=${s?.wasmToken} plain=${s?.plainToken}`,
  );
  check('wasm proof: the reader breaks no CSP directive', broken.length === 0, broken.join('; '));
  await ctx.close();
}

// ---- the gating probe: the same WASM code without the token ----
{
  // Every engine here gates WebAssembly compilation on the token
  // (Chromium, Firefox, and this WebKit build; the old WebKitGTK 2.52
  // note predates upstream gating). Without it the widget must error.
  // A mismatch fails the run: the per-engine gating claim needs a look.
  const { ctx, s, broken } = await load('/notoken.html');
  check(
    'gating probe: the page settles with both widgets decided',
    !!s?.settled,
    JSON.stringify(s),
  );
  check(
    `gating probe (${engineName}): the control still mounts live`,
    s?.plain.live === true,
    JSON.stringify(s?.plain),
  );
  check(
    `gating probe (${engineName}): without the token the WASM widget errors`,
    s?.wasm.state === 'error' && s?.wasm.live !== true,
    JSON.stringify(s?.wasm),
  );
  check('gating probe: the reader breaks no CSP directive', broken.length === 0, broken.join('; '));
  await ctx.close();
}

check(
  'no request beyond the bundle itself was made',
  folded.requests
    .filter((p) => p !== '/favicon.ico')
    .every((p) => p === '/' || p === '/notoken.html'),
  folded.requests.join(','),
);

await browser.close();
folded.server.close();
finish('WASM RUN');
