import { readFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import path from 'node:path';
import { type Locator, type Page, test as base, expect } from '@playwright/test';
import { PAGES } from './pages.ts';

const TYPES: Record<string, string> = { '.html': 'text/html', '.png': 'image/png' };

/**
 * A website on this computer that holds the exported pages. A test whose page or widget asks
 * for anything beyond it fails.
 */
export const test = base.extend<{ nothingFromOutside: void }, { site: string }>({
  site: [
    async ({}, give) => {
      const server = createServer(async (request, response) => {
        const { pathname } = new URL(request.url ?? '/', 'http://site');
        const rel = decodeURIComponent(pathname).replace(/\/$/, '/index.html');
        const type = TYPES[path.extname(rel)] ?? 'application/octet-stream';
        const file = await readFile(path.join(PAGES, rel)).catch(() => null);
        response.writeHead(file ? 200 : 404, { 'content-type': type }).end(file);
      });
      await new Promise<void>((ready) => server.listen(0, '127.0.0.1', ready));
      const address = server.address();
      if (!address || typeof address === 'string') throw new Error('the server has no port');
      await give(`http://127.0.0.1:${address.port}`);
      server.closeAllConnections();
      server.close();
    },
    { scope: 'worker' },
  ],
  nothingFromOutside: [
    async ({ context }, give) => {
      const asked: string[] = [];
      const isOutside = (url: URL) =>
        /^https?:$/.test(url.protocol) && url.hostname !== '127.0.0.1';
      await context.route(isOutside, (route) => {
        asked.push(route.request().url());
        return route.abort();
      });
      await give();
      expect(asked, 'asked of the outside').toEqual([]);
    },
    { auto: true },
  ],
});

/** Scrolls to the widget with this alternative text, and gives its frame once it runs. */
export async function comeTo(page: Page, alt: string) {
  const poster = page.getByRole('img', { name: alt, exact: true });
  // A page shown over the widget comes after it.
  const frame = page.getByTitle(alt, { exact: true }).first();
  // The frame takes the poster's place as soon as the window is near.
  await expect(async () => {
    await poster.or(frame).first().scrollIntoViewIfNeeded({ timeout: 500 });
  }).toPass();
  await expect(frame).toBeInViewport();
  await expect(poster).toBeHidden();
  // An opacity of 0 counts as visible to Playwright, not to a reader.
  await expect(frame).toHaveCSS('opacity', '1');
  return frame;
}

/** Where an element is in the window. */
export async function boxOf(element: Pick<Locator, 'boundingBox'>) {
  const box = await element.boundingBox();
  if (!box) throw new Error('the element is not shown');
  return box;
}
