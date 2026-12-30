import { readFile } from 'node:fs/promises';
import path from 'node:path';
import { expect } from '@playwright/test';
import { getDocument } from 'pdfjs-dist/legacy/build/pdf.mjs';
import { PAGES } from './pages.ts';
import { boxOf, test } from './reader.ts';

test('the page holds the paper with the numbers of its PDF', async ({ page, site }) => {
  await page.goto(`${site}/the garden/`);
  const main = page.getByRole('main');
  const onPage = plain(await main.innerText());
  const inPdf = plain(await textOfPdf('the garden'));
  for (const text of [
    'The Garden Paper',
    'An Author',
    'It is about a garden.',
    '1 Soil',
    'as Section 2 and Equation (1) say of light, and as an older book knew [1].',
    'Clay holds more of it.',
    'Figure 1: A pond.',
    '2 Light',
    'Figure 5 counts what grew, Figure 1 shows where, and Table 1 lists the beds.',
    'Figure 5: What grew.',
    'Table 1: The beds.',
    'North 12',
    '2.1 Shade',
    'A Tools',
    'Everything else was borrowed1 and given back',
    '[1] A. Gardener. On Growing. 1911.',
  ]) {
    expect.soft(inPdf, 'the PDF').toContain(text);
    expect.soft(onPage, 'the page').toContain(text);
  }
  await expect(main.locator('math mfrac')).toHaveCount(1);

  // No link runs a script, nor does a sign of a formula.
  const scripts = main.locator('[href^="javascript:" i]');
  await expect(scripts).toHaveCount(0);

  // Each link leads to what it names.
  const links = await main.locator('a[href^="#"]').evaluateAll((all) =>
    all.map((link) => {
      const id = decodeURIComponent(link.getAttribute('href') ?? '').slice(1);
      return `${link.textContent} -> ${document.getElementById(id)?.textContent ?? 'nothing'}`;
    }),
  );
  const leads = links.map(plain);
  expect(leads.filter((link) => link.endsWith('-> nothing'))).toEqual([]);
  for (const link of [
    /^2 -> 2 Light/,
    /^1 -> .*\(1\)$/,
    /^5 -> .*Figure 5: What grew\./,
    /^1 -> .*Figure 1: A pond\./,
    /^1 -> .*Table 1: The beds\./,
    /^1 -> \[1\] A\. Gardener\./,
    /^1 -> .*Clay holds more of it\./,
    /^2\.1 Shade -> 2\.1 Shade/,
  ]) {
    expect.soft(leads).toContainEqual(expect.stringMatching(link));
  }
});

test('the options of the page shape it and leave the PDF', async ({ page, site }) => {
  await page.setViewportSize({ width: 1600, height: 900 });
  const contents = page.getByRole('navigation', { name: 'Contents' });
  const text = page.getByText('The beds lie side by side');
  const abstract = page.getByText('Where the beds go.');
  const download = page.getByRole('link', { name: 'Download PDF' });
  const description = page.locator('meta[name=description]');
  /** How much of the main part's width the text takes. */
  const share = async () => (await boxOf(text)).width / (await boxOf(page.getByRole('main'))).width;

  await page.goto(`${site}/left/`);
  const [list, beside] = [await boxOf(contents), await boxOf(text)];
  expect(list.x + list.width).toBeLessThan(beside.x);
  expect(await share()).toBeLessThan(0.7);
  await expect(download).toHaveCount(0);
  await expect(description).toHaveAttribute('content', 'Where the beds go.');
  await expect(page.locator('html')).toHaveAttribute('lang', 'en');
  await page.setViewportSize({ width: 800, height: 900 });
  expect((await boxOf(contents)).y).toBeGreaterThan((await boxOf(abstract)).y);
  expect((await boxOf(contents)).y).toBeLessThan((await boxOf(text)).y);
  await page.setViewportSize({ width: 1600, height: 900 });

  await page.goto(`${site}/top/`);
  expect((await boxOf(contents)).y).toBeLessThan((await boxOf(abstract)).y);
  expect(await share()).toBeGreaterThan(0.9);
  await expect(download).toHaveAttribute('href', 'paper.pdf');
  await expect(description).toHaveAttribute('content', 'Beds & paths');
  await expect(page.locator('html')).toHaveAttribute('lang', 'pt-BR');

  await page.goto(`${site}/off/`);
  await expect(text).toBeVisible();
  await expect(contents).toHaveCount(0);
  expect(await share()).toBeLessThan(0.7);

  const [left, top, off] = await Promise.all(['left', 'top', 'off'].map(pdfWithoutId));
  expect(top).toBe(left);
  expect(off).toBe(left);
});

test('a website finds its anchors, and its own parts keep their look', async ({ page, site }) => {
  const html = await readFile(path.join(PAGES, 'top', 'index.html'), 'utf8');
  for (const [anchor, times] of [
    [/<title>/g, 1],
    [/<\/title><meta name="description"/g, 1],
    [/<meta name="generator" content="Maleficium \d+\.\d+\.\d+[^"]*">/g, 1],
    [/name="generator"/g, 1],
    [/<main>/g, 1],
    [/<main\b/g, 1],
    [/<\/main>/g, 1],
    [/<a id="pdf-link"/g, 1],
  ] as const) {
    expect.soft(html.match(anchor) ?? [], `${anchor}`).toHaveLength(times);
  }

  // A site's build puts its own parts at the anchors.
  const parts = `<header id="site"><h1>Site</h1><h2>Blog</h2><nav><a href="/">Home</a></nav>
    <p>Text <code>code</code> <button>Press</button></p>
    <ul><li>Item</li></ul><table><tr><th>Head</th><td>Cell</td></tr></table>
    <figure><img alt="" /><figcaption>Caption</figcaption></figure>
    <article><section><pre>pre</pre><blockquote>Quote</blockquote></section></article></header>`;
  await page.route('**/top/', (route) =>
    route.fulfill({
      contentType: 'text/html',
      body: html
        .replace('</title>', '</title><style>main { width: 500px; padding: 7px; }</style>')
        .replace('<main>', `${parts}<main><a href="/">Back</a>`),
    }),
  );
  await page.goto(`${site}/top/`);
  await expect(page.locator('body > main')).toHaveCount(1);
  await expect(page.locator('main > footer.m-colophon:last-child')).toHaveText(
    'Made with Maleficium',
  );
  await expect(page.locator('main')).toHaveCSS('width', '500px');
  await expect(page.locator('main')).toHaveCSS('padding', '7px');

  // No rule of the page reaches a shadow root, only what the body hands down. The sizing of
  // boxes is the one thing that the page sets on every element.
  const differences = await page.locator('#site').evaluate((header) => {
    const bare = document.createElement('div');
    bare.attachShadow({ mode: 'open' }).innerHTML =
      `<style>* { box-sizing: border-box }</style>${header.outerHTML}`;
    header.after(bare);
    const copies = bare.shadowRoot?.querySelectorAll('#site, #site *') ?? [];
    return [header, ...header.querySelectorAll('*')].flatMap((element, i) => {
      const [own, without] = [getComputedStyle(element), getComputedStyle(copies[i])];
      return Array.from(own)
        .filter((name) => own.getPropertyValue(name) !== without.getPropertyValue(name))
        .map((name) => `${element.localName}: ${name}`);
    });
  });
  expect(differences).toEqual([]);
});

/** `text` with one space for each run of white space. */
function plain(text: string) {
  return text.replace(/\s+/g, ' ').trim();
}

async function textOfPdf(name: string) {
  const data = new Uint8Array(await readFile(path.join(PAGES, name, 'paper.pdf')));
  const pdf = await getDocument({ data, verbosity: 0 }).promise;
  let text = '';
  for (let n = 1; n <= pdf.numPages; n++) {
    const { items } = await (await pdf.getPage(n)).getTextContent();
    for (const item of items) if ('str' in item) text += item.str + (item.hasEOL ? '\n' : '');
  }
  return text;
}

/** The PDF, but for the id that TeX makes of the main file's name. */
async function pdfWithoutId(name: string) {
  const pdf = await readFile(path.join(PAGES, name, 'paper.pdf'), 'latin1');
  return pdf.replace(/\/ID\s*\[.*?\]/s, '');
}
