import { cpSync, renameSync } from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { type Locator, type Page, expect } from '@playwright/test';
import { PAGES } from './pages.ts';
import { boxOf, comeTo, test } from './reader.ts';

const WIDGETS = ['What grew', 'What grew in the south', 'A box', 'A filled box', 'A spy'];

for (const [place, address] of [
  ['in its paper', '/the garden/'],
  ['at its own address', '/the garden/widgets/spy/'],
]) {
  test(`a widget ${place} cannot act as the site`, async ({ page, site }) => {
    await page.goto(`${site}/left/`);
    await page.evaluate(() => {
      localStorage.setItem('login', 'a reader');
      document.cookie = 'login=a-reader; path=/';
    });
    await page.goto(site + address);
    const title = await page.title();
    const frame = place === 'in its paper' ? await comeTo(page, 'A spy') : page.locator('iframe');
    const spy = frame.contentFrame();

    await expect(spy.getByRole('listitem')).toHaveText([
      'read the page: refused',
      'change the page: refused',
      'read what the site stores: refused',
      'change what the site stores: refused',
      'read the cookies: refused',
      'read another page: refused',
    ]);
    await spy.getByRole('link', { name: 'Leave the paper' }).click();
    await spy.getByRole('button', { name: 'Stay' }).click();
    await expect(spy.getByRole('button')).toHaveText('Stayed');
    expect(page.url()).toBe(new URL(site + address).href);
    expect(await page.title()).toBe(title);
    expect(await page.evaluate(() => localStorage.getItem('login'))).toBe('a reader');
  });
}

test('a paper puts no script on its page and loads nothing from a site', async ({ page, site }) => {
  const ran: string[] = [];
  page.on('dialog', async (dialog) => {
    ran.push(dialog.message());
    await dialog.dismiss();
  });
  const asked: string[] = [];
  page.on('request', (request) => asked.push(request.url()));
  await page.goto(`${site}/reach/`);
  await expect(page.getByRole('heading', { name: 'A binding' })).toBeVisible();
  const parts = await page.locator('article svg, article svg a').all();
  expect(parts.length).toBeGreaterThan(1);
  for (const part of [...parts, page.getByText('A word to click.')]) {
    await part.click({ force: true });
  }
  expect(ran).toEqual([]);
  expect(
    asked.filter((url) => !url.startsWith(`${site}/reach/`) && !url.startsWith('data:')),
  ).toEqual([]);
  expect(page.url()).toBe(`${site}/reach/`);
});

test('a widget runs with its files, its options and a site it asks for', async ({ page, site }) => {
  // The address of the other site is answered here, not by the network.
  await page.route('https://player.test/**', (route) =>
    route.fulfill({
      contentType: 'text/html',
      body: `<p></p><script>
        localStorage.setItem('volume', 'loud');
        document.querySelector('p').textContent = origin + ' is ' + localStorage.getItem('volume');
      </script>`,
    }),
  );
  await page.goto(`${site}/the garden/`);
  for (const [alt, title, sum] of [
    ['What grew', 'Beans, 50% & more', 'Sum: 42'],
    ['What grew in the south', 'Peas', 'Sum: 9'],
  ]) {
    const widget = (await comeTo(page, alt)).contentFrame();
    await expect(widget.getByRole('heading')).toHaveText(title);
    await expect(widget.getByRole('heading')).toHaveCSS('color', 'rgb(1, 2, 3)');
    await expect(widget.getByText('Sum')).toHaveText(sum);
    expect(await isDrawn(widget.getByRole('img', { name: 'A leaf' }))).toBe(true);
  }

  const frame = page.getByTitle('What grew', { exact: true }).first();
  const widget = frame.contentFrame();
  const ask = (message: object) =>
    widget
      .locator('body')
      .evaluate((_, asked) => parent.postMessage({ mfw: 1, ...asked }, '*'), message);
  const player = () => page.frames().find((f) => f.url().startsWith('https://player.test/'));
  /** Where the other site is in the widget. */
  const place = async () => {
    const element = await player()?.frameElement();
    if (!element) return null;
    const [inner, outer] = [await boxOf(element), await boxOf(frame)];
    return [inner.x - outer.x, inner.y - outer.y, inner.width, inner.height].map(Math.round);
  };

  await ask({ type: 'embed-open', url: 'https://player.test/film', rect: [10, 20, 200, 80] });
  await expect(widget.getByText('open.')).toBeVisible();
  await expect.poll(place).toEqual([10, 20, 200, 80]);
  await expect.poll(() => player()?.locator('p').textContent()).toBe('https://player.test is loud');
  // The reader can click it: the widget is not in front.
  await player()?.locator('p').click();
  await ask({ type: 'embed-move', rect: [30, 5, 100, 60] });
  await expect.poll(place).toEqual([30, 5, 100, 60]);
  await ask({ type: 'embed-close' });
  await expect.poll(() => player()).toBeUndefined();
  await ask({ type: 'embed-open', url: 'http://player.test/film', rect: [10, 20, 200, 80] });
  await expect(widget.getByText('open.')).toHaveText('open.closed.refused.');
});

for (const place of ['on a website', 'on a disk without a network']) {
  test(`a page ${place} is whole`, async ({ page, context, site }) => {
    if (place === 'on a website') {
      await page.goto(`${site}/the garden/`);
    } else {
      await context.setOffline(true);
      await page.goto(onDisk('the garden'));
    }
    await expect(page.getByRole('heading', { name: 'The Garden Paper' })).toBeVisible();
    expect(await isDrawn(page.getByRole('figure', { name: 'A pond.' }).getByRole('img'))).toBe(
      true,
    );
    expect(await isDrawn(page.getByAltText('What grew', { exact: true }))).toBe(true);
    const widget = await comeTo(page, 'What grew');
    await expect(widget.contentFrame().getByText('Sum')).toHaveText('Sum: 42');
  });
}

for (const way of ['with scripts off', 'in print']) {
  test.describe(() => {
    test.use({ javaScriptEnabled: way === 'in print' });
    test(`a page ${way} has its text and its posters`, async ({ page, site }) => {
      await page.goto(`${site}/the garden/`);
      if (way === 'in print') {
        await comeTo(page, 'A box');
        await page.emulateMedia({ media: 'print' });
      }
      const text = await page.getByRole('main').innerText();
      for (const part of [
        'It is about a garden.',
        'Clay holds more of it.',
        'Figure 5: What grew.',
        'Moss grows on the north side',
        'Everything else was borrowed',
        'On Growing',
      ]) {
        expect(text).toContain(part);
      }
      for (const alt of WIDGETS) {
        const poster = page.getByRole('img', { name: alt, exact: true });
        // Nothing lies over it.
        await poster.click({ trial: true });
        const { width, height } = await boxOf(poster);
        expect(width / height).toBeCloseTo(alt === 'A spy' ? 4 / 3 : 2, 1);
      }
    });
  });
}

test('a widget is as high as its content', async ({ page, site }) => {
  await page.goto(`${site}/the garden/`);
  const frame = await comeTo(page, 'A box');
  const box = frame.contentFrame().locator('div');
  const setHeight = (height: number) =>
    box.evaluate((element, px) => (element.style.height = `${px}px`), height);
  const isHigh = (height: number) =>
    expect.poll(async () => Math.round((await boxOf(frame)).height)).toBe(height);

  await isHigh(200);
  // Between 120 pixels and twice the window's height.
  for (const [content, shown] of [
    [20, 120],
    [700, 700],
    [5000, 1440],
    [300, 300],
  ]) {
    await setHeight(content);
    await isHigh(shown);
  }

  // One that fills its frame has the poster's shape.
  const filled = await boxOf(await comeTo(page, 'A filled box'));
  expect(filled.width / filled.height).toBeCloseTo(2, 1);

  // The text below a widget stays where the reader has it.
  const read = page.getByText('Moss grows on the north side');
  await read.scrollIntoViewIfNeeded();
  const { y } = await boxOf(read);
  for (const height of [400, 300]) {
    await setHeight(height);
    await isHigh(height);
    await expect.poll(async () => Math.abs((await boxOf(read)).y - y)).toBeLessThan(3);
  }
});

/** What the paper's stylesheet, page colour and fonts give in each mode. */
const LOOKS = {
  light: { page: 'rgb(250, 240, 230)', accent: 'rgb(120, 70, 30)' },
  dark: { page: 'rgb(30, 20, 10)', accent: 'rgb(210, 160, 120)' },
};

async function looks(page: Page, box: Locator, mode: keyof typeof LOOKS) {
  await expect(page.locator('body')).toHaveCSS('background-color', LOOKS[mode].page);
  await expect(page.getByRole('main')).toHaveCSS('font-family', /^"?TeX Gyre Pagella/);
  await expect(page.getByRole('figure', { name: 'A pond.' }).getByRole('img')).toHaveCSS(
    'background-color',
    'rgb(232, 240, 216)',
  );
  await expect(box.contentFrame().locator('div')).toHaveText(
    `${mode}, ${LOOKS[mode].accent}, "TeX Gyre Pagella", Palatino, Georgia, serif`,
  );
}

test('the page and its widgets have the look of the paper in both modes', async ({
  page,
  site,
}) => {
  const control = page.getByRole('button', { name: /colour mode/i });
  await page.goto(`${site}/the garden/`);
  let box = await comeTo(page, 'A box');
  await looks(page, box, 'light');

  // The system's mode, until the reader chooses.
  await page.emulateMedia({ colorScheme: 'dark' });
  await looks(page, box, 'dark');
  await page.emulateMedia({ colorScheme: 'light' });
  await looks(page, box, 'light');
  while (!/dark/i.test(await control.innerText())) await control.click();
  await looks(page, box, 'dark');
  await page.reload();
  box = await comeTo(page, 'A box');
  await looks(page, box, 'dark');
});

test('a website sets the mode of a page', async ({ page, site }) => {
  await page.route('**/the%20garden/', async (route) => {
    const response = await route.fetch();
    const script = "<script>document.documentElement.setAttribute('data-m-mode', 'dark')</script>";
    const body = (await response.text()).replace('</title>', `</title>${script}`);
    await route.fulfill({ response, body });
  });
  await page.goto(`${site}/the garden/`);
  const box = await comeTo(page, 'A box');
  await looks(page, box, 'dark');
  await expect(page.getByRole('button', { name: /colour mode/i })).toBeHidden();
  await page.evaluate(() => document.documentElement.setAttribute('data-m-mode', 'light'));
  await looks(page, box, 'light');
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.evaluate(() => document.documentElement.setAttribute('data-m-mode', 'system'));
  await looks(page, box, 'dark');
  expect(await page.evaluate(() => localStorage.length)).toBe(0);
});

test('an open preview shows a later compile at the same place', async ({ page }, info) => {
  const shown = info.outputPath('page');
  cpSync(path.join(PAGES, 'before'), shown, { recursive: true });
  cpSync(path.join(PAGES, 'after'), info.outputPath('next'), { recursive: true });
  await page.goto(pathToFileURL(path.join(shown, 'index.html')).href);
  const read = page.getByText('Lettuce bolts');
  await comeTo(page, 'A box');
  // The card of a citation and the text of a note are no part of the place.
  await read.getByRole('link', { name: '1', exact: true }).first().hover();
  await expect(page.getByRole('tooltip')).toBeVisible();
  await read.evaluate((element) => {
    scrollBy({ top: element.getBoundingClientRect().top + 5, behavior: 'instant' });
  });

  renameSync(shown, info.outputPath('earlier'));
  renameSync(info.outputPath('next'), shown);
  await expect(page.getByRole('heading', { name: 'Weather' })).toBeAttached();
  const box = page.getByTitle('A box', { exact: true }).contentFrame();
  await expect(box.getByText('Changed')).toBeAttached();
  await expect.poll(async () => Math.abs((await boxOf(read)).y + 5)).toBeLessThan(3);
});

function onDisk(name: string) {
  return pathToFileURL(path.join(PAGES, name, 'index.html')).href;
}

function isDrawn(picture: Locator) {
  return picture.evaluate((img) => img instanceof HTMLImageElement && img.naturalWidth > 0);
}
