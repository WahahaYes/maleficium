// What the browser drivers (reader-run, wasm-cells, article-run,
// article-frame-run) share: their flags, the engine --browser names (Firefox
// by default), check() and the run's exit, polling, and contexts whose pages
// record CSP violations.
import { chromium, firefox, webkit } from 'playwright-core';

export const arg = (name) => {
  const i = process.argv.indexOf(name);
  return i < 0 ? null : process.argv[i + 1];
};
const engines = { chromium, firefox, webkit };
export const engineName = arg('--browser') ?? 'firefox';

/** Launches the engine; exits 2 with `usage` when it or a `required` flag is missing. */
export function launch(usage, required, options = {}) {
  if (!engines[engineName] || required.some((flag) => !arg(flag))) {
    console.error(`usage: node ${usage} [--browser chromium|firefox|webkit]`);
    process.exit(2);
  }
  return engines[engineName].launch(options);
}

let failed = 0;
export const check = (name, ok, detail = '') => {
  console.log(`${ok ? 'ok' : 'FAIL'}: ${engineName}: ${name}${ok ? '' : ` -- ${detail}`}`);
  if (!ok) failed++;
};
export function finish(run) {
  console.log(`${run}: ${failed ? `${failed} failed` : 'all green'} (${engineName})`);
  process.exit(failed ? 1 : 0);
}

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
export async function until(fn, ms = 30_000) {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    const v = await fn();
    if (v) return v;
    await sleep(150);
  }
  return null;
}

export const manifestOf = (html) =>
  JSON.parse(/<script type="application\/json" id="mfw-manifest">(.*?)<\/script>/s.exec(html)[1]);

/** A context whose pages push each CSP violation but the favicon's onto window.__csp. */
export async function cspContext(browser, options = {}) {
  const ctx = await browser.newContext(options);
  await ctx.addInitScript(() => {
    window.__csp = [];
    document.addEventListener('securitypolicyviolation', (e) => {
      if (e.blockedURI.endsWith('/favicon.ico')) return;
      window.__csp.push(`${e.violatedDirective} ${e.blockedURI}`);
    });
  });
  return ctx;
}
export const violations = (page) => page.evaluate(() => window.__csp);
