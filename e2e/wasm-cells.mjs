// WASM cell: wasm-sum@1, a custom runtime that compiles WebAssembly, runs
// live in the wasm paper's single-file export and in its Article tab page,
// whose policy allows it:
//
//   node e2e/wasm-cells.mjs --single <file.html> --article <file.html> --browser chromium|firefox|webkit
//
// make test-papers writes both (tests/papers.rs) and runs this in all three
// engines. Needs a browser for playwright-core (npx playwright-core install ...).
import { pathToFileURL } from 'node:url';
import { arg, check, cspContext, finish, launch, until, violations } from './browser.mjs';

const browser = await launch('e2e/wasm-cells.mjs --single <file.html> --article <file.html>', [
  '--single',
  '--article',
]);
for (const flag of ['--single', '--article']) {
  const ctx = await cspContext(browser);
  const page = await ctx.newPage();
  await page.goto(pathToFileURL(arg(flag)).href);
  // fig-demo runs wasm-sum@1; it mounts once near the screen.
  const fig = page.locator('figure[data-widget="fig-demo"]');
  await fig.scrollIntoViewIfNeeded();
  const live = await until(() => fig.evaluate((f) => f.classList.contains('live')));
  const broken = await violations(page);
  check(
    `${flag.slice(2)}: the WASM widget runs live`,
    live === true && broken.length === 0,
    JSON.stringify([await fig.getAttribute('data-state'), broken]),
  );
  await ctx.close();
}
await browser.close();
finish('WASM RUN');
