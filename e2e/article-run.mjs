// Article check: a headless browser (Firefox unless --browser says otherwise)
// loads the single-file export of the playground paper from file:// and
// drives the article's own interactivity, one `// ----` section per feature,
// each saying what it checks.
//
//   node e2e/article-run.mjs --single <file.html> [--browser chromium|firefox|webkit]
//
// make test-papers exports the playground paper (tests/papers.rs) and calls this with it.
import { readFile } from 'node:fs/promises';
import { pathToFileURL } from 'node:url';
import { arg, check, finish, launch, sleep, until } from './browser.mjs';

const browser = await launch('e2e/article-run.mjs --single <file.html>', ['--single']);
const url = pathToFileURL(arg('--single')).href;

async function open(path = '', opts = {}) {
  const ctx = await browser.newContext({ viewport: { width: 1000, height: 760 }, ...opts });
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
  await ctx.close();
}

// ---- a drawing ----
// A TikZ drawing shows with its text, on the paper's colour in dark mode too,
// and shrinks to a narrow page, at the size a box of its figure gives it. The
// text after it has its own alignment. One in a line of text, a figure's too, or
// a caption keeps its place there, in the text's colour, or in black on a fill.
{
  const { ctx, page } = await open('', {
    colorScheme: 'dark',
    viewport: { width: 400, height: 760 },
  });
  const d = await page.evaluate(() => {
    const svg = document.querySelector('article figure svg.ltx_picture');
    const box = svg?.getBoundingClientRect();
    return {
      text: svg?.textContent.includes('under the curve'),
      width: box?.width,
      height: box?.height,
      right: box?.right,
      grounds: [...document.querySelectorAll('figure svg.ltx_picture')]
        .filter((e) => !e.closest('figcaption, .ltx_p'))
        .map((e) => getComputedStyle(e).backgroundColor),
      scaled: +document
        .querySelector('figure svg.ltx_picture:not(:has(text, foreignObject))')
        ?.getAttribute('width'),
      aligned: ['A label under', 'A label at', 'A left label', 'Plain text after']
        .map((start) =>
          [...document.querySelectorAll('.ltx_p')].find((p) => p.textContent.startsWith(start)),
        )
        .flatMap((p) => p && [p.previousElementSibling, p])
        .map((e) => e && getComputedStyle(e).textAlign.replace('-webkit-', '')),
      tops: [...document.querySelectorAll('.ltx_minipage > * > svg.ltx_align_right')].map(
        (e) => e.getBoundingClientRect().top,
      ),
      page: document.documentElement.scrollWidth,
    };
  });
  check(
    'a drawing shows on the paper colour, within a narrow page, the text after it aligned',
    d.text &&
      d.width > 200 &&
      d.height > 40 &&
      d.right <= 400 &&
      d.page <= 400 &&
      d.grounds.length === 2 &&
      d.grounds.every((ground) => ground === 'rgb(255, 255, 255)') &&
      d.scaled > 200 &&
      d.aligned.join() === 'center,center,right,right,start,left,right,start' &&
      d.tops.length === 2 &&
      d.tops[0] === d.tops[1],
    JSON.stringify(d),
  );
  const marks = await page.evaluate(() =>
    [...document.querySelectorAll('.ltx_p > * > svg.ltx_picture, figcaption svg.ltx_picture')].map(
      (svg) => {
        const mark = svg.closest('.ltx_inline-block');
        const text = mark.previousSibling ?? mark.nextSibling;
        const range = document.createRange();
        range.selectNodeContents(text);
        const line = [...range.getClientRects()].at(-1);
        const box = svg.getBoundingClientRect();
        const style = getComputedStyle(svg);
        const ink = getComputedStyle(svg.querySelector('path')).stroke;
        const filled = !!svg.querySelector('[fill="#FFFF00"]');
        return {
          off: Math.abs((box.top + box.bottom - line.top - line.bottom) / 2),
          plain: style.padding === '0px' && style.backgroundColor === 'rgba(0, 0, 0, 0)',
          ink: ink === (filled ? 'rgb(0, 0, 0)' : getComputedStyle(text.parentElement).color),
          joined: !!mark.previousSibling || /^(: | starts)/.test(text.data),
        };
      },
    ),
  );
  check(
    'a drawing in a line of text or a caption is part of the line',
    marks.length === 6 && marks.every((m) => m.off < 4 && m.plain && m.ink && m.joined),
    JSON.stringify(marks),
  );
  const rules = await page.evaluate(() =>
    [...document.querySelectorAll('.ltx_p .ltx_rule')].map((rule) => {
      const box = rule.getBoundingClientRect();
      const { backgroundColor, color } = getComputedStyle(rule);
      return [Math.round(box.width), Math.round(box.height), backgroundColor === color];
    }),
  );
  check(
    'a rule shows at its size in the text colour',
    JSON.stringify(rules) === '[[152,1,true]]',
    JSON.stringify(rules),
  );
  await ctx.close();
}

// ---- a listing ----
// Its arrow downloads the listing's text.
{
  const { ctx, page } = await open();
  const arrow = page.locator('.ltx_listing_data a');
  const [download] = await Promise.all([
    page.waitForEvent('download', { timeout: 5_000 }).catch(() => null),
    arrow.click(),
  ]);
  const text = download && (await readFile(await download.path(), 'utf8'));
  check(
    "a listing's arrow downloads its text",
    text === 'def double(x):\n    return 2 * x',
    JSON.stringify(text),
  );
  await ctx.close();
}

// ---- widgets side by side, scripts off ----
// Their posters and captions stay inside the figure that holds the pair.
{
  const { ctx, page } = await open('', { javaScriptEnabled: false });
  const below = await page.evaluate(() => {
    const pair = document.querySelector('.ltx_flex_figure:has([data-widget])').parentElement;
    const bottom = (e) => e.getBoundingClientRect().bottom;
    return Math.max(...[...pair.querySelectorAll('*')].map(bottom)) - bottom(pair);
  });
  check('a pair of posters stays inside its figure', below < 1, String(below));
  await ctx.close();
}

// ---- example folders ----
// Each folder of examples/widgets draws its content in both colour modes, on
// the page's background, with no script error and no request to another site.
// The video player loads on its click, over the thumbnail.
{
  const drawn = {
    'fig-chart': () => document.querySelectorAll('#view .mark-symbol path').length > 300,
    'fig-plotly': () => document.querySelectorAll('#view .scatterlayer .js-line').length === 2,
    'fig-model': () => {
      const canvas = document.getElementById('view');
      const copy = Object.assign(document.createElement('canvas'), { width: 60, height: 60 });
      document.getElementById('in').click(); // draws, so the picture can be read
      const pen = copy.getContext('2d');
      pen.drawImage(canvas, 0, 0, 60, 60);
      return pen.getImageData(0, 0, 60, 60).data.some((value) => value > 0);
    },
    'fig-table': () => document.querySelectorAll('tbody tr').length === 9,
    'fig-video': () => document.querySelector('video').duration === 9,
    'fig-youtube': () => document.querySelector('img').naturalWidth > 0,
  };
  for (const colorScheme of ['light', 'dark']) {
    const { ctx, page } = await open('', { colorScheme, reducedMotion: 'reduce' });
    const errors = [];
    const requests = [];
    page.on('pageerror', (e) => errors.push(e.message));
    await ctx.route(/^https?:/, (route) => {
      requests.push(route.request().url());
      return route.fulfill({ contentType: 'text/html', body: 'the player' });
    });
    const background = await page.evaluate(() => getComputedStyle(document.body).backgroundColor);
    for (const [id, isDrawn] of Object.entries(drawn)) {
      const figure = page.locator(`[id="${id}"]`);
      await figure.scrollIntoViewIfNeeded();
      const frame = await (await figure.locator('iframe').elementHandle()).contentFrame();
      let state = [];
      const ok = await until(async () => {
        // A frame that is still loading cannot answer yet.
        const ask = (question) => frame.evaluate(question).catch(() => null);
        const own = await ask(() => getComputedStyle(document.body).backgroundColor);
        state = [await ask(isDrawn), own];
        return state[0] && own === background;
      }, 15_000);
      check(
        `${id} draws in ${colorScheme} mode on the page's background`,
        ok,
        JSON.stringify([...state, background]),
      );
    }
    check(
      `the example folders load nothing from another site in ${colorScheme} mode`,
      requests.length === 0 && errors.length === 0,
      JSON.stringify([requests, errors]),
    );
    const figure = page.locator('[id="fig-youtube"]');
    let box = '';
    await until(async () => {
      const last = box;
      box = JSON.stringify(await figure.boundingBox());
      return box === last && (await figure.evaluate((f) => f.classList.contains('live')));
    });
    await figure.locator('iframe').first().contentFrame().locator('#player').click();
    check(
      'a click on the thumbnail opens the player',
      await until(() => requests.some((url) => url.includes('/embed/CCmTY0PKGDs')), 5_000),
      JSON.stringify(requests),
    );
    await ctx.close();
  }
}

await browser.close();
finish('ARTICLE RUN');
