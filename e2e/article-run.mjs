// Article check: a headless browser (Firefox unless --browser says otherwise)
// loads the single-file export of the playground paper from file:// and
// drives the article's own interactivity, one `// ----` section per feature,
// each saying what it checks. No CSP violation throughout.
//
//   node e2e/article-run.mjs --single <file.html> [--browser chromium|firefox|webkit]
//
// make test-papers exports the playground paper (tests/papers.rs) and calls this with it.
import { chromium, firefox, webkit } from 'playwright-core';
import { pathToFileURL } from 'node:url';

const arg = (name) => {
  const i = process.argv.indexOf(name);
  return i < 0 ? null : process.argv[i + 1];
};
const single = arg('--single');
const engines = { chromium, firefox, webkit };
const engineName = arg('--browser') ?? 'firefox';
if (!single || !engines[engineName]) {
  console.error(
    'usage: node e2e/article-run.mjs --single <file.html> [--browser chromium|firefox|webkit]',
  );
  process.exit(2);
}
const url = pathToFileURL(single).href;

let failed = 0;
const check = (name, ok, detail = '') => {
  console.log(`${ok ? 'ok' : 'FAIL'}: ${engineName}: ${name}${ok ? '' : ` -- ${detail}`}`);
  if (!ok) failed++;
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const browser = await engines[engineName].launch();

async function open(path = '', opts = {}) {
  const ctx = await browser.newContext({ viewport: { width: 1000, height: 760 }, ...opts });
  await ctx.addInitScript(() => {
    window.__csp = [];
    document.addEventListener('securitypolicyviolation', (e) => {
      window.__csp.push(`${e.violatedDirective} ${e.blockedURI}`);
    });
  });
  const page = await ctx.newPage();
  await page.goto(url + path);
  return { ctx, page };
}

const proofsOf = (page) =>
  page.evaluate(() =>
    [...document.querySelectorAll('article details.ltx_proof')].map((d) => ({
      open: d.open,
      summary: d.querySelector(':scope > summary')?.textContent.trim() ?? '',
      qed: !!d.querySelector('.m-qed'),
    })),
  );

// ---- scripts off: proofs read open ----
// Proofs are <details> that stay open without scripts.
{
  const { ctx, page } = await open('', { javaScriptEnabled: false });
  const p = await proofsOf(page);
  check(
    'scripts off: every proof is an open details with its title as the summary',
    p.length === 2 && p.every((x) => x.open && /^Proof/.test(x.summary)),
    JSON.stringify(p),
  );
  check(
    'scripts off: no div proof is left unfolded',
    (await page.locator('article div.ltx_proof').count()) === 0,
  );
  await ctx.close();
}

// ---- proofs ----
// With scripts on they start folded, toggle by click and keyboard, and open
// for print.
{
  const { ctx, page } = await open();
  let p = await proofsOf(page);
  check(
    'proofs start folded with scripts on',
    p.length === 2 && p.every((x) => !x.open),
    JSON.stringify(p),
  );
  check(
    "the author's proof title is the summary",
    p.some((x) => /^Proof of Theorem\s*\d+\.?$/.test(x.summary)),
    JSON.stringify(p.map((x) => x.summary)),
  );
  check(
    'each proof keeps its drawn end mark',
    p.every((x) => x.qed),
    JSON.stringify(p),
  );
  const first = page.locator('article details.ltx_proof > summary').first();
  await first.click();
  p = await proofsOf(page);
  const bodyShown = await page.evaluate(() => {
    const d = document.querySelector('article details.ltx_proof');
    const para = d.querySelector(':scope > .ltx_para');
    return !!para && para.getBoundingClientRect().height > 0;
  });
  check(
    'a click on the summary unfolds the proof',
    p[0].open && !p[1].open && bodyShown,
    JSON.stringify(p),
  );
  await first.click();
  check('a second click folds it again', !(await proofsOf(page))[0].open);
  await first.focus();
  await page.keyboard.press('Enter');
  check('Enter on the focused summary unfolds it', (await proofsOf(page))[0].open);
  await page.keyboard.press('Enter');
  check('Enter again folds it', !(await proofsOf(page))[0].open);

  await page.evaluate(() => window.dispatchEvent(new Event('beforeprint')));
  const printed = await proofsOf(page);
  await page.evaluate(() => window.dispatchEvent(new Event('afterprint')));
  const after = await proofsOf(page);
  check(
    'printing unfolds every proof and folds them back after',
    printed.every((x) => x.open) && after.every((x) => !x.open),
    JSON.stringify([printed, after]),
  );
  check('no csp violations on the article', (await page.evaluate(() => window.__csp)).length === 0);
  await ctx.close();
}

// ---- landing inside a proof opens it ----
{
  const probe = await open();
  const inner = await probe.page.evaluate(
    () =>
      document.querySelectorAll('article details.ltx_proof')[1]?.querySelector('[id]')?.id ?? '',
  );
  await probe.ctx.close();
  check('the second proof has an anchor inside it', !!inner);
  if (inner) {
    const { ctx, page } = await open('#' + encodeURIComponent(inner));
    const p = await proofsOf(page);
    check(
      'a page opened at an anchor inside a proof unfolds that proof only',
      !p[0].open && p[1].open,
      JSON.stringify(p),
    );
    await ctx.close();
  }
}

// ---- citation cards ----
// A citation shows its bibliography entry in a card on hover and on keyboard
// focus (no ids, no "Cited by" back-links), hides on leave and Escape, and
// still jumps to the entry on click.
{
  const { ctx, page } = await open();
  const cardState = () =>
    page.evaluate(() => {
      const c = document.getElementById('m-cite-card');
      if (!c) return null;
      const r = c.getBoundingClientRect();
      return {
        shown: !c.hidden && getComputedStyle(c).display !== 'none',
        text: c.textContent.replace(/\s+/g, ' ').trim(),
        ids: c.querySelectorAll('[id]').length,
        cited: c.querySelectorAll('.ltx_bib_cited').length,
        role: c.getAttribute('role'),
        inView: r.left >= 0 && r.top >= 0 && r.right <= innerWidth && r.bottom <= innerHeight,
        describedBy: [...document.querySelectorAll('[aria-describedby="m-cite-card"]')].length,
      };
    });
  // The citation link whose bibliography entry mentions `who`.
  const linkTo = (who, nth = 0) =>
    page.evaluateHandle(
      ([w, n]) =>
        [...document.querySelectorAll('article cite a[href^="#"]')].filter((a) => {
          const li = document.getElementById(a.getAttribute('href').slice(1));
          return li && li.textContent.includes(w);
        })[n] ?? null,
      [who, nth],
    );
  const cites = await page.locator('article cite a[href^="#"]').count();
  check('the article has citation links', cites >= 6, String(cites));
  let s = await cardState();
  check('the card starts hidden', !!s && !s.shown && s.role === 'tooltip', JSON.stringify(s));

  const knuth = (await linkTo('Knuth')).asElement();
  await knuth.scrollIntoViewIfNeeded();
  await knuth.hover();
  s = await cardState();
  check(
    'hovering a citation shows its entry in the card',
    s.shown && /TeXbook|T\s*e\s*X\s*book/i.test(s.text) && s.text.includes('Knuth'),
    JSON.stringify(s),
  );
  check(
    'the card copies no ids and no "Cited by" back-links',
    s.ids === 0 && s.cited === 0 && !/Cited by/.test(s.text),
    JSON.stringify(s),
  );
  check('the card sits inside the viewport', s.inView, JSON.stringify(s));
  check('the hovered link is described by the card', s.describedBy === 1, JSON.stringify(s));

  await page.mouse.move(5, 5);
  await sleep(400);
  s = await cardState();
  check('leaving the link hides the card', !s.shown && s.describedBy === 0, JSON.stringify(s));

  // In a multi-citation each link previews its own entry.
  const lamport = (await linkTo('Lamport', 1)).asElement() ?? (await linkTo('Lamport')).asElement();
  await lamport.hover();
  s = await cardState();
  check(
    'a multi-citation link previews its own entry',
    s.shown && s.text.includes('Lamport') && !s.text.includes('Knuth'),
    JSON.stringify(s),
  );
  await page.mouse.move(5, 5);
  await sleep(400);

  const cover = (await linkTo('Cover')).asElement();
  await cover.focus();
  s = await cardState();
  check(
    'keyboard focus on a citation shows the card',
    s.shown && s.text.includes('Cover'),
    JSON.stringify(s),
  );
  await page.keyboard.press('Escape');
  s = await cardState();
  check('Escape hides the card', !s.shown, JSON.stringify(s));

  const target = await knuth.getAttribute('href');
  await knuth.hover();
  await knuth.click();
  await sleep(100);
  s = await cardState();
  const hash = await page.evaluate(() => decodeURIComponent(location.hash));
  check(
    'a click still jumps to the entry and hides the card',
    !s.shown && hash === decodeURIComponent(target),
    JSON.stringify([hash, target, s.shown]),
  );
  check('no csp violations with the card', (await page.evaluate(() => window.__csp)).length === 0);
  await ctx.close();
}

// ---- live equations ----
// With scripts off they show the PDF's values. With scripts on an inline one
// gets controls (a slider recomputes, reset restores) and a mode=widget one
// mounts the liveeq@1 frame (a typed value is clamped, every copy of a param
// follows).
const liveOf = (page) =>
  page.evaluate(() => {
    const m = document.querySelector('math.m-liveeq-eq-binary-entropy');
    const pm = document.querySelector('math.m-liveeq-eq-parabola');
    return {
      p: m?.querySelector('.m-param-p')?.textContent ?? null,
      h: m?.querySelector('.m-result-1')?.textContent ?? null,
      xs: pm ? [...pm.querySelectorAll('.m-param-x')].map((t) => t.textContent) : [],
      y: pm?.querySelector('.m-result-1')?.textContent ?? null,
      controls: document.querySelectorAll('.m-liveeq-controls').length,
    };
  });
{
  const { ctx, page } = await open('', { javaScriptEnabled: false });
  const s = await liveOf(page);
  check(
    "scripts off: live equations show the PDF's values and no controls",
    s.p === '0.25' && s.h === '0.811' && s.y === '2.25' && s.controls === 0,
    JSON.stringify(s),
  );
  await ctx.close();
}
{
  const { ctx, page } = await open();
  let s = await liveOf(page);
  check(
    'an inline live equation gets its controls under it, at the defaults',
    s.controls === 1 && s.p === '0.25' && s.h === '0.811',
    JSON.stringify(s),
  );
  const range = page.locator('.m-liveeq-controls input[type=range][aria-label="p"]');
  await range.fill('0.5');
  s = await liveOf(page);
  check(
    'moving the slider recomputes the result',
    s.p === '0.50' && s.h === '1.000',
    JSON.stringify(s),
  );
  await page.locator('.m-liveeq-reset').first().click();
  s = await liveOf(page);
  check('reset restores the defaults', s.p === '0.25' && s.h === '0.811', JSON.stringify(s));

  // mode=widget: the liveeq@1 frame mounts when near the screen, the
  // equation being its poster until it is ready.
  const fig = page.locator('figure[data-widget="eq-parabola"]');
  check('a widget-mode equation is a mount figure', (await fig.count()) === 1);
  await fig.scrollIntoViewIfNeeded();
  let state = null;
  for (let i = 0; i < 100 && state !== 'ready'; i++) {
    await sleep(100);
    state = await fig.getAttribute('data-state');
  }
  check('the liveeq@1 widget reaches ready', state === 'ready', String(state));
  const inner = page
    .frameLocator('figure[data-widget="eq-parabola"] iframe')
    .frameLocator('iframe');
  const box = inner.locator('input[type=number][aria-label="x value"]');
  await box.fill('-5');
  await box.press('Enter');
  await box.blur();
  const xs = await inner.locator('.m-param-x').allTextContents();
  const y = await inner.locator('.m-result-1').textContent();
  check(
    'in the widget, a typed value is clamped and every copy of the param follows',
    xs.length === 2 && xs.every((x) => x === '\u22122.0') && y === '4.00',
    JSON.stringify([xs, y]),
  );
  check(
    'no csp violations with live equations',
    (await page.evaluate(() => window.__csp)).length === 0,
  );
  await ctx.close();
}

// ---- document params ----
// The playground's `cutoff` (default 0.80, owned by the paper): with scripts
// off its text, its control's place and the equation using it show the
// PDF's value. With scripts on its control moves the text, an inline
// equation, a widget-mode equation and the bound chart (bars at or above
// the cutoff in the accent colour) together.
const docOf = (page) =>
  page.evaluate(() => {
    const m = document.querySelector('math.m-liveeq-eq-margin');
    return {
      texts: [...document.querySelectorAll('.m-docparam-cutoff')].map((t) => t.textContent),
      control: document.querySelector('.m-paramcontrol-cutoff')?.textContent ?? null,
      inputs: document.querySelectorAll('.m-paramcontrol-cutoff input').length,
      eq: m?.querySelector('.m-param-cutoff')?.textContent ?? null,
      margin: m?.querySelector('.m-result-1')?.textContent ?? null,
    };
  });
const ACCENT = '#2a78d6';
const accentBars = (frame) =>
  frame
    .locator('.mark-rect path')
    .evaluateAll(
      (ps, c) => ps.filter((p) => (p.getAttribute('fill') || '').toLowerCase() === c).length,
      ACCENT,
    );
async function ready(page, id) {
  const fig = page.locator(`figure[data-widget="${id}"]`);
  await fig.scrollIntoViewIfNeeded();
  let state = null;
  for (let i = 0; i < 100 && state !== 'ready'; i++) {
    await sleep(100);
    state = await fig.getAttribute('data-state');
  }
  return state;
}
{
  const { ctx, page } = await open('', { javaScriptEnabled: false });
  const d = await docOf(page);
  check(
    "scripts off: a document param shows the PDF's value everywhere",
    d.texts.length === 2 &&
      d.texts.every((t) => t === '0.80') &&
      d.control === '0.80' &&
      d.inputs === 0 &&
      d.eq === '0.80' &&
      d.margin === '0.09',
    JSON.stringify(d),
  );
  await ctx.close();
}
{
  const { ctx, page } = await open();
  let d = await docOf(page);
  check(
    'its control becomes a slider and a number box, at the default',
    d.inputs === 2 && d.texts.every((t) => t === '0.80') && d.margin === '0.09',
    JSON.stringify(d),
  );
  check('the chart bound to it reaches ready', (await ready(page, 'fig-cutoff')) === 'ready');
  const chart = page.frameLocator('figure[data-widget="fig-cutoff"] iframe').frameLocator('iframe');
  const before = await accentBars(chart);
  check('the bound chart starts at the default cutoff', before === 3, String(before));
  check('the widget-mode equation reaches ready', (await ready(page, 'eq-gap')) === 'ready');
  const gap = page.frameLocator('figure[data-widget="eq-gap"] iframe').frameLocator('iframe');
  check(
    'a widget-mode equation draws no control for a document param',
    (await gap.locator('input[aria-label="cutoff"]').count()) === 0 &&
      (await gap.locator('input[aria-label="g"]').count()) === 1,
  );
  await page.locator('.m-paramcontrol-cutoff input[type=range]').fill('0.85');
  d = await docOf(page);
  check(
    'moving the control moves its text and the inline equation',
    d.texts.every((t) => t === '0.85') && d.eq === '0.85' && d.margin === '0.04',
    JSON.stringify(d),
  );
  let after = before;
  for (let i = 0; i < 50 && after === before; i++) {
    await sleep(100);
    after = await accentBars(chart);
  }
  check('the bound chart follows the cutoff', after === 2, String(after));
  const gapText = await gap.locator('.m-result-1').textContent();
  check('the widget-mode equation follows the cutoff', gapText === '0.14', String(gapText));
  check(
    'no csp violations with document params',
    (await page.evaluate(() => window.__csp)).length === 0,
  );
  await ctx.close();
}

// ---- composed widgets ----
// The playground's `window` (default 5) is declared by the paper and taken
// over by smooth@1, a project runtime drawn with kit modules: its kit slider
// is the only control, and moving it moves the text, a live equation and
// chart-kernel@1 (chart@1 extended with its own tooltip part), which follows
// the param: the lags inside the window in the accent colour, and
// lag-readout@1, a runtime with no sources that shows the lag it implies.
const windowOf = (page) =>
  page.evaluate(() => {
    const m = document.querySelector('math.m-liveeq-eq-lag');
    return {
      texts: [...document.querySelectorAll('.m-docparam-window')].map((t) => t.textContent),
      controls: document.querySelectorAll('.m-paramcontrol-window').length,
      eq: m?.querySelector('.m-param-window')?.textContent ?? null,
      lag: m?.querySelector('.m-result-1')?.textContent ?? null,
    };
  });
{
  const { ctx, page } = await open('', { javaScriptEnabled: false });
  const d = await windowOf(page);
  check(
    "scripts off: a param a widget takes over shows the PDF's value",
    d.texts.length === 1 && d.texts[0] === '5' && d.eq === '5' && d.lag === '2.0',
    JSON.stringify(d),
  );
  await ctx.close();
}
{
  const { ctx, page } = await open();
  check('the kit runtime reaches ready', (await ready(page, 'fig-smooth')) === 'ready');
  check('the extended chart reaches ready', (await ready(page, 'fig-kernel')) === 'ready');
  check('the runtime with no sources reaches ready', (await ready(page, 'fig-lag')) === 'ready');
  const smooth = page
    .frameLocator('figure[data-widget="fig-smooth"] iframe')
    .frameLocator('iframe');
  const kernel = page
    .frameLocator('figure[data-widget="fig-kernel"] iframe')
    .frameLocator('iframe');
  const slider = smooth.locator('.mkit-control input[type=range]');
  let d = await windowOf(page);
  check(
    "the widget's kit slider is the param's only control, at the paper's default",
    d.controls === 0 &&
      (await slider.count()) === 1 &&
      (await slider.isEnabled()) &&
      (await slider.inputValue()) === '5' &&
      d.texts[0] === '5' &&
      d.lag === '2.0',
    JSON.stringify(d),
  );
  const before = await accentBars(kernel);
  check('the extended chart starts at the default window', before === 5, String(before));
  await slider.fill('9');
  let after = before;
  for (let i = 0; i < 50 && after === before; i++) {
    await sleep(100);
    after = await accentBars(kernel);
  }
  check('the extended chart follows the kit slider', after === 9, String(after));
  d = await windowOf(page);
  check(
    'the kit slider moves the text and the live equation',
    d.texts[0] === '9' && d.eq === '9' && d.lag === '4.0',
    JSON.stringify(d),
  );
  check(
    'the kit runtime redraws at the new window',
    (await smooth.locator('html').getAttribute('data-window')) === '9',
  );
  const lag = page.frameLocator('figure[data-widget="fig-lag"] iframe').frameLocator('iframe');
  check(
    'the runtime with no sources follows the kit slider',
    (await lag.locator('html').getAttribute('data-window')) === '9' &&
      ((await lag.locator('#readout').textContent()) ?? '').includes('4.0 steps'),
  );
  await kernel.locator('.mark-rect path').first().hover();
  let tip = '';
  for (let i = 0; i < 20 && !tip.startsWith('Kernel'); i++) {
    await sleep(100);
    tip = (await kernel.locator('#tip').textContent()) ?? '';
  }
  check(
    "hovering a bar shows the extension's tooltip, not chart@1's",
    tip.startsWith('Kernel at lag 0') && tip.includes('0.111'),
    JSON.stringify(tip.slice(0, 120)),
  );
  check(
    'no csp violations with composed widgets',
    (await page.evaluate(() => window.__csp)).length === 0,
  );
  await ctx.close();
}

// ---- linked selections: a brush on the loss curve lights the gradient bars ----
// fig-smooth (smooth@1) and fig-steps (chart@1) bind the selection `steps`.
// Dragging across the curve colours the bars of the brushed steps; a click
// on the curve clears them.
{
  const { ctx, page } = await open('', { viewport: { width: 1000, height: 1100 } });
  check('the brushed curve reaches ready', (await ready(page, 'fig-smooth')) === 'ready');
  check('the linked chart reaches ready', (await ready(page, 'fig-steps')) === 'ready');
  const smooth = page
    .frameLocator('figure[data-widget="fig-smooth"] iframe')
    .frameLocator('iframe');
  const steps = page.frameLocator('figure[data-widget="fig-steps"] iframe').frameLocator('iframe');
  check('nothing is brushed at first', (await accentBars(steps)) === 0);
  await page.evaluate(() =>
    document.querySelector('figure[data-widget="fig-smooth"]').scrollIntoView({ block: 'start' }),
  );
  await sleep(300);
  const box = await smooth.locator('.mkit-brush').boundingBox();
  const y = box.y + box.height / 2;
  // From about step 60 to step 80 of 120, inside the plot.
  await page.mouse.move(box.x + box.width * 0.55, y);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width * 0.62, y, { steps: 4 });
  await page.mouse.move(box.x + box.width * 0.7, y, { steps: 4 });
  await page.mouse.up();
  let lit = 0;
  for (let i = 0; i < 50 && lit === 0; i++) {
    await sleep(100);
    lit = await accentBars(steps);
  }
  check('brushing the curve colours the bars of those steps', lit > 5 && lit < 40, String(lit));
  check(
    'the curve reports the brushed steps',
    / Steps \d+ to \d+ average /.test((await smooth.locator('#readout').textContent()) ?? ''),
  );
  const again = await smooth.locator('.mkit-brush').boundingBox();
  await page.mouse.click(again.x + again.width * 0.1, again.y + again.height / 2);
  let left = lit;
  for (let i = 0; i < 50 && left !== 0; i++) {
    await sleep(100);
    left = await accentBars(steps);
  }
  check('a click on the curve clears the bars', left === 0, String(left));
  check(
    'no csp violations with linked selections',
    (await page.evaluate(() => window.__csp)).length === 0,
  );
  await ctx.close();
}

await browser.close();
console.log(
  failed
    ? `ARTICLE RUN: ${failed} failed (${engineName})`
    : `ARTICLE RUN: all green (${engineName})`,
);
process.exit(failed ? 1 : 0);
