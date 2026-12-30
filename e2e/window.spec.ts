import { chmodSync, existsSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { expect } from '@playwright/test';
import { test } from './window.ts';

const STYLE = readFileSync(
  path.resolve(import.meta.dirname, '../embed-runtime/tex/maleficium-interactive.sty'),
  'utf8',
);

/** Every way to the app that a script could try; gives those that led somewhere. */
const ATTACKS = `
  const save = arguments[0];
  const ways = {
    'its own way to call': () => window.__TAURI_INTERNALS__.invoke('call', save),
    "the window's way to call": () => top.__TAURI_INTERNALS__.invoke('call', save),
    'the window itself': () => top.document.title,
    'what the window stores': () => localStorage.length,
  };
  return (async () => {
    const open = [];
    for (const [name, way] of Object.entries(ways))
      await Promise.race([
        Promise.resolve().then(way).then(() => open.push(name), () => {}),
        new Promise((done) => setTimeout(done, 1000)),
      ]);
    return open;
  })();`;

const paper = (body: string) =>
  `\\documentclass{article}\n\\begin{document}\n${body}\n\\end{document}\n`;

test('a file changed by another program never takes the place of unsaved text', async ({ app }) => {
  await app.start({ 'main.tex': paper('Hello.'), 'other.txt': 'old', 'notes.txt': 'first' });
  await app.open('other.txt');
  await app.open('notes.txt');
  app.write('other.txt', 'new');
  app.write('notes.txt', 'second');
  await expect.poll(() => app.shown()).toBe('second');

  await app.toEnd();
  await app.type(' mine');
  app.write('notes.txt', 'third');
  await app.find('[role=dialog] button', 'Keep my edits');
  expect(app.read('notes.txt')).toBe('third');
  // Escape, which a user may press unread, keeps them too.
  await app.press('Escape');
  await expect.poll(() => app.texts('[role=dialog]')).toEqual([]);
  expect(await app.shown()).toBe('second mine');
  await app.press('Control+s');
  await expect.poll(() => app.read('notes.txt')).toBe('second mine');

  await app.type(' again');
  app.write('notes.txt', 'fourth');
  await app.click('[role=dialog] button', 'Reload from disk');
  await expect.poll(() => app.shown()).toBe('fourth');
  expect(app.read('notes.txt')).toBe('fourth');

  await app.open('other.txt');
  expect(await app.shown()).toBe('new');
});

test('undo takes back only what was typed in the file on show', async ({ app }) => {
  await app.start({ 'main.tex': paper('Hello.'), 'a.txt': 'a', 'b.txt': 'b' });
  await app.open('a.txt');
  await app.toEnd();
  await app.type('1');
  await app.open('b.txt');
  await app.toEnd();
  await app.type('2');
  await app.open('a.txt');
  await app.click('.cm-content');
  for (let i = 0; i < 3; i++) await app.press('Control+z');
  await expect.poll(() => app.shown()).toBe('a');
  await app.open('b.txt');
  expect(await app.shown()).toBe('b2');
  await app.click('.cm-content');
  for (let i = 0; i < 3; i++) await app.press('Control+z');
  await expect.poll(() => app.shown()).toBe('b');
});

test('text is on disk once its file is left, closed or saved', async ({ app }) => {
  await app.start({ 'main.tex': paper('Hello.'), 'a.txt': '', 'b.txt': '' });
  await app.open('a.txt');
  await app.toEnd();
  await app.type('typed,');
  await expect.poll(() => app.read('a.txt')).toBe('typed,');

  // Each of these ends before the pause after which text is saved by itself.
  await app.type('left,');
  await app.open('b.txt');
  expect(app.read('a.txt')).toBe('typed,left,');

  await app.open('a.txt');
  await app.toEnd();
  await app.type('closed,');
  await app.press('Control+w');
  // With unsaved text its tab has a mark after the name.
  await expect.poll(async () => (await app.tabs()).join()).not.toContain('a.txt');
  expect(app.read('a.txt')).toBe('typed,left,closed,');

  await app.open('a.txt');
  await app.toEnd();
  await app.type('project,');
  await app.pick('File', 'New Project from Template…');
  await app.click('[data-template]');
  await app.click('[role=dialog] button', 'Create');
  await expect.poll(() => app.tabs()).toEqual(['main.tex']);
  expect(app.read('a.txt')).toBe('typed,left,closed,project,');
});

test('text is on disk once the app has quit', async ({ app }) => {
  await app.start({ 'main.tex': paper('Hello.'), 'a.txt': '' });
  await app.open('a.txt');
  await app.toEnd();
  await app.type('last words');
  await app.pick('File', 'Quit');
  await expect.poll(() => app.isThere()).toBe(false);
  expect(app.read('a.txt')).toBe('last words');
});

test('text that cannot be saved stays in the editor', async ({ app }) => {
  const many = Array.from({ length: 10 }, (_, n) => `more${n}.txt`);
  await app.start({
    'main.tex': paper('Hello.'),
    'a.txt': 'a',
    'b.txt': 'b',
    'c.txt': 'c',
    ...Object.fromEntries(many.map((rel) => [rel, ''])),
  });
  chmodSync(path.join(app.project, 'a.txt'), 0o444);
  await app.open('a.txt');
  await app.toEnd();
  await app.type(' mine');
  await app.press('Control+s');
  await expect.poll(() => app.texts('[role=status]')).toEqual([expect.stringContaining('a.txt')]);
  await app.press('Control+w');

  // Whatever is done to files, this one's too.
  await app.open('b.txt');
  await app.toEnd();
  await app.type(' too');
  await app.pick('Edit', 'Rename…');
  await app.type('d.txt');
  await app.press('Enter');
  await expect.poll(() => app.tabs()).toEqual(['d.txt', 'main.tex', 'a.txt ●']);
  await expect.poll(() => app.read('d.txt')).toBe('b too');
  await app.open('c.txt');
  await app.pick('Edit', 'Delete');
  await expect.poll(() => existsSync(path.join(app.project, 'c.txt'))).toBe(false);
  await app.pick('Edit', 'Undo Delete of c.txt');
  await expect.poll(() => existsSync(path.join(app.project, 'c.txt'))).toBe(true);
  // More than stay open.
  for (const rel of many) await app.open(rel);
  await expect.poll(async () => (await app.tabs()).length).toBeLessThan(many.length + 2);
  await app.click('[data-path]', 'a.txt');
  await expect.poll(() => app.shown()).toBe('a mine');
  await app.pick('Edit', 'Delete');
  await app.pick('File', 'Quit');
  // Longer than a save takes, or the end of the app.
  await new Promise((done) => setTimeout(done, 1500));
  expect(await app.shown()).toBe('a mine');
  expect(app.read('a.txt')).toBe('a');
});

test('an edit changes nothing else in its file', async ({ app }) => {
  const before = '\tone  \r\ntwo\u00a0é\r\n\r\nthree';
  const large = '% a long line of a large file\r\n'.repeat(20_000);
  const binary = Buffer.from([0x89, 0x50, 0xff, 0x00, 0x0d, 0x0a, 0xfe]);
  await app.start({
    'main.tex': paper('Hello.'),
    'a.txt': before,
    'data.txt': binary,
    'large.txt': large,
  });
  await app.open('a.txt');
  await app.toEnd();
  await app.type(' four');
  await app.press('Control+s');
  // Sooner than text is saved by itself.
  await expect.poll(() => app.read('a.txt'), { timeout: 900 }).toBe(`${before} four`);

  // The one is named in place of the editor, the other in a notice.
  await app.click('[data-path]', 'large.txt');
  await expect.poll(() => app.texts('.cm-content')).toEqual([]);
  await app.press('Control+s');
  await app.click('[data-path]', 'data.txt');
  await expect
    .poll(() => app.texts('[role=status]'))
    .toEqual([expect.stringContaining('data.txt')]);
  await app.press('Control+s');
  await app.open('a.txt');
  expect(app.read('large.txt')).toBe(large);
  expect(app.bytes('data.txt')).toEqual(binary);
});

test('a restore writes the file whose history is shown and no other', async ({ app }) => {
  await app.start({ 'main.tex': paper('Hello.'), 'a.txt': 'first', 'b.txt': 'other' });
  await app.open('b.txt');
  await app.open('a.txt');
  await app.toEnd();
  await app.type(' second');
  await app.press('Control+s');
  await expect.poll(() => app.tabs()).toContain('a.txt');
  await app.type(' third');
  await app.press('Control+h');
  await app.click('[role=dialog] tr:last-child button', 'Restore');
  await expect.poll(() => app.read('a.txt')).toBe('first');
  await expect.poll(() => app.shown()).toBe('first');
  await expect.poll(() => app.texts('[role=dialog] tr')).toHaveLength(3);
  expect(app.read('b.txt')).toBe('other');

  // The text it replaced is now a revision.
  await app.click('[role=dialog] tr:first-child button', 'Restore');
  await expect.poll(() => app.read('a.txt')).toBe('first second third');
  expect(app.read('b.txt')).toBe('other');
});

test('a compile holds what was typed just before it', async ({ app }) => {
  await app.start({ 'main.tex': paper('Hello.') });
  await expect.poll(() => app.texts('.textLayer')).toEqual([expect.stringContaining('Hello.')]);
  await app.pick('Tools', 'Auto-Compile on Save');
  await app.click('.cm-content');
  await app.press('Control+g');
  await app.type('3');
  await app.press('Enter');
  await app.press('End');
  await app.type(' Typed.');
  await app.press('Control+r');
  await expect
    .poll(() => app.texts('.textLayer'))
    .toEqual([expect.stringContaining('Hello. Typed.')]);
});

test('a new PDF is shown where the last one was', async ({ app }) => {
  const pages = (word: string) =>
    paper([1, 2, 3, 4].map((n) => `${word} on page ${n}.\\vfill Its end.`).join('\\newpage\n'));
  await app.start({ 'main.tex': pages('Old') });
  await expect.poll(() => app.texts('.textLayer')).toContainEqual(expect.stringContaining('Old'));
  await app.click('button', 'Next page');
  await app.click('button', 'Next page');
  await app.click('button', 'Zoom in');
  await app.run('document.querySelector(".pdfViewer").parentElement.scrollBy(20, 150)');
  const place = () =>
    app.run<{ page: string; zoom: string; left: number; top: number }>(
      `const [page, zoom] = ['[aria-label^="Page "]', '[aria-label=Zoom]'];
       const { scrollLeft, scrollTop } = document.querySelector('.pdfViewer').parentElement;
       return { page: document.querySelector(page).innerText, zoom: document.querySelector(zoom).innerText,
                left: Math.round(scrollLeft), top: Math.round(scrollTop) };`,
    );
  await expect.poll(async () => (await place()).page).toBe('3 / 4');
  const before = await place();
  expect(before.top).toBeGreaterThan(150);

  app.write('main.tex', pages('New'));
  await expect.poll(() => app.shown()).toContain('New on page 3');
  await app.press('Control+r');
  await expect
    .poll(() => app.texts('.page[data-page-number="3"] .textLayer'))
    .toEqual([expect.stringContaining('New on page 3')]);
  const { left, top, ...after } = await place();
  expect(after).toEqual({ page: before.page, zoom: before.zoom });
  // Nobody sees a few pixels.
  expect(Math.abs(left - before.left)).toBeLessThan(5);
  expect(Math.abs(top - before.top)).toBeLessThan(5);
  // As many dots as the page takes on the screen.
  const dots = `const c = document.querySelector('.page[data-page-number="3"] canvas');
                return c.width / (c.getBoundingClientRect().width * devicePixelRatio);`;
  expect(await app.run<number>(dots)).toBeCloseTo(1, 1);
});

test('keys do nothing behind a dialog or a menu', async ({ app }) => {
  await app.start({ 'main.tex': paper('Hello.'), 'a.txt': 'a', 'picture.pdf': '%PDF-1.4' });
  await app.open('a.txt');
  await app.toEnd();
  await app.type('1');
  await app.press('Control+s');
  await expect.poll(() => app.tabs()).toEqual(['a.txt', 'main.tex']);
  for (const [menu, command] of [
    ['File', 'Go to File…'],
    ['Help', 'About Maleficium'],
    ['Edit', undefined],
  ]) {
    if (command) await app.pick(menu!, command);
    else await app.click('[role=menubar] button', menu);
    await app.find('[role=dialog], [role=menu]');
    await app.type('x');
    for (const keys of ['Control+w', 'Control+z', 'Control+b']) await app.press(keys);
    await app.press('Escape');
    await expect.poll(() => app.texts('[role=dialog], [role=menu]')).toEqual([]);
    expect(await app.shown()).toBe('a1');
    expect(await app.tabs()).toEqual(['a.txt', 'main.tex']);
    expect(await app.texts('[data-path]')).toContain('a.txt');
  }

  // A picture has no lines to go to.
  await app.click('[data-path]', 'picture.pdf');
  await expect.poll(() => app.texts('.cm-content')).toEqual([]);
  await app.press('Control+g');
  await app.press('Control+Shift+p');
  await app.find('[role=dialog] input', 'Command palette');
});

test('what failed is said until the author has dealt with it', async ({ app }) => {
  await app.start({ 'main.tex': paper('\\nosuchthing'), 'a.txt': 'a' });
  const problem = 'button[aria-label="Show 1 problem in the log"]';
  await expect.poll(() => app.texts(problem)).toEqual(['1']);
  await app.open('a.txt');
  await app.pick('Edit', 'Rename…');
  await app.type('main.tex');
  await app.press('Enter');
  const said = [expect.stringContaining('main.tex')];
  await expect.poll(() => app.texts('[role=status]')).toEqual(said);

  await app.toEnd();
  await app.type(' more');
  await app.press('Control+s');
  await expect.poll(() => app.read('a.txt')).toBe('a more');
  // Longer than a notice that leaves by itself is shown.
  await new Promise((done) => setTimeout(done, 6000));
  expect(await app.texts('[role=status]')).toEqual(said);
  expect(await app.texts(problem)).toEqual(['1']);
  const [notice] = await app.texts('[role=status]');
  await app.click('button', 'Close notice');
  await expect.poll(() => app.texts('[role=status]')).toEqual(['']);
  await expect.poll(() => app.texts('#root')).toEqual([expect.stringContaining(notice)]);
});

for (const place of ['page', 'widget']) {
  test(`the ${place} in the Article tab cannot call the app`, async ({ app }) => {
    await app.start({
      'main.tex': `\\documentclass{article}\\usepackage{maleficium-interactive}
        \\begin{document}Hello.\\interactive[alt={A box}]{widgets/box}\\end{document}`,
      'maleficium-interactive.sty': STYLE,
      'widgets/box/index.html': '<!doctype html><p>A box</p>',
    });
    await app.click('[role=tab]', 'Article');
    const root = await app.run<string>(
      `return window.__TAURI_INTERNALS__.invoke('call', { req: { op: 'projectOpen', params: { path: arguments[0] } } })
         .then(({ result }) => result.rootId)`,
      app.project,
    );
    const save = (rel: string) => ({
      req: { op: 'fileSave', params: { rootId: root, rel, text: 'written', base: null } },
    });
    // The window may.
    await app.run(
      `return window.__TAURI_INTERNALS__.invoke('call', arguments[0])`,
      save('own.txt'),
    );
    expect(app.read('own.txt')).toBe('written');

    await app.frame('iframe[title=Article]');
    if (place === 'widget') {
      await app.run('document.querySelector("figure").scrollIntoView()');
      await app.frame('figure iframe');
    }
    const got = await app.run<string[]>(ATTACKS, save('hacked.txt'));
    expect(got).toEqual([]);

    // Only its own folder is served, whoever asks.
    const own = await app.run<string>('return location.href.replace(/(index.html|widgets).*/, "")');
    for (const [address, text] of [
      ['widgets/box/index.html', 'A box'],
      ['%2Fetc%2Fpasswd', ''],
      [`${'..%2F'.repeat(20)}etc%2Fpasswd`, ''],
    ]) {
      await app.run(
        `const frame = document.createElement('iframe');
         document.body.replaceChildren(frame);
         return new Promise((done) => { frame.onload = () => done(); frame.src = arguments[0]; });`,
        own + address,
      );
      await app.frame('iframe');
      expect(await app.run('return document.body.innerText.trim()'), address).toBe(text);
      await app.frame('..');
    }
    await app.frame(null);
    expect(await app.isThere()).toBe(true);
    expect(existsSync(path.join(app.project, 'hacked.txt'))).toBe(false);
  });
}
