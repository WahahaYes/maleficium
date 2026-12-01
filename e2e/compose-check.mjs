// Composed-widget check for agent-run.py's `composed_bundle` oracle: in a
// single-file bundle, moving the kit controls of the widget that owns a
// document param reaches a widget that follows it.
//
//   node e2e/compose-check.mjs <spec.json>
//
// spec: {single, owner, follower, local, out}. Opens the bundle from file://
// in headless Chromium, waits for both widgets to reach ready, records the
// bridge messages the follower's frame receives, then sets every kit control
// (`.mkit-control` input or select) in the owner's frame to another value.
// Writes {ok, detail, got} to `out`: ok when the follower received a `param`
// message for its local name and no CSP violation was reported.
import { readFileSync, writeFileSync } from 'node:fs';
import { pathToFileURL } from 'node:url';
import { chromium } from 'playwright-core';

const spec = JSON.parse(readFileSync(process.argv[2], 'utf8'));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const result = { ok: false, detail: '', got: [] };

async function widgetFrame(page, id) {
  const fig = page.locator(`figure[data-widget="${id}"]`);
  await fig.scrollIntoViewIfNeeded();
  let state = null;
  for (let i = 0; i < 150 && state !== 'ready'; i++) {
    await sleep(100);
    state = await fig.getAttribute('data-state');
  }
  if (state !== 'ready') return { state };
  const outer = await (await fig.locator('iframe').elementHandle()).contentFrame();
  const inner = await (await outer.locator('iframe').elementHandle()).contentFrame();
  return { state, frame: inner };
}

const browser = await chromium.launch();
try {
  const page = await browser.newPage({ viewport: { width: 1000, height: 900 } });
  await page.addInitScript(() => {
    window.__csp = [];
    document.addEventListener('securitypolicyviolation', (e) => {
      window.__csp.push(`${e.violatedDirective} ${e.blockedURI}`);
    });
  });
  await page.goto(pathToFileURL(spec.single).href);
  const follower = await widgetFrame(page, spec.follower);
  const owner = await widgetFrame(page, spec.owner);
  if (!owner.frame || !follower.frame) {
    result.detail = `not ready: owner ${owner.state}, follower ${follower.state}`;
  } else {
    await follower.frame.evaluate(() => {
      window.__mfwGot = [];
      window.addEventListener('message', (e) => window.__mfwGot.push(e.data));
    });
    const moved = await owner.frame.evaluate(() => {
      const out = [];
      for (const el of document.querySelectorAll('.mkit-control input, .mkit-control select')) {
        if (el.disabled) continue;
        if (el.tagName === 'SELECT') {
          if (el.options.length < 2) continue;
          el.selectedIndex = el.selectedIndex === 0 ? 1 : 0;
          el.dispatchEvent(new Event('change', { bubbles: true }));
        } else if (el.type === 'checkbox') {
          el.click();
        } else if (el.type === 'range' || el.type === 'number') {
          const lo = Number(el.min || 0);
          const hi = Number(el.max || 100);
          el.value = String(Number(el.value) === hi ? lo : hi);
          el.dispatchEvent(new Event('input', { bubbles: true }));
          el.dispatchEvent(new Event('change', { bubbles: true }));
        } else continue;
        out.push(el.type || el.tagName);
      }
      return out;
    });
    let got = [];
    for (let i = 0; i < 50; i++) {
      await sleep(100);
      got = await follower.frame.evaluate(() =>
        window.__mfwGot.filter((d) => d && d.mfw === 1 && d.type === 'param'),
      );
      if (got.some((d) => d.name === spec.local)) break;
    }
    result.got = got.slice(0, 5);
    const csp = await page.evaluate(() => window.__csp);
    const reached = got.some((d) => d.name === spec.local);
    result.ok = moved.length > 0 && reached && csp.length === 0;
    result.detail = !moved.length
      ? `the owner ${spec.owner} has no enabled kit control to move`
      : !reached
        ? `moving ${moved.join(', ')} in ${spec.owner} sent ${spec.follower} no \`${spec.local}\``
        : csp.length
          ? `csp violations: ${csp.slice(0, 3).join('; ')}`
          : `moving ${moved.join(', ')} in ${spec.owner} reached ${spec.follower} as \`${spec.local}\``;
  }
} catch (e) {
  result.detail = `error: ${e}`;
} finally {
  await browser.close();
  writeFileSync(spec.out, JSON.stringify(result));
}
