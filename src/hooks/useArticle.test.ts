import { beforeEach, expect, it, vi } from 'vitest';

/** The hook's state and refs, in the order it asks for them. */
let cells: unknown[] = [];
let next = 0;
const cell = (first: unknown) => {
  if (next === cells.length) cells.push(first);
  return next++;
};
vi.mock('react', () => ({
  useState: (first: unknown) => {
    const n = cell(first);
    return [cells[n], (value: unknown) => (cells[n] = value)];
  },
  useRef: (current: unknown) => cells[cell({ current })],
  useCallback: (f: unknown) => cells[cell(f)],
}));
vi.mock('../lib/article.tauri', () => ({ openArticle: vi.fn() }));
vi.mock('../lib/texFiles', () => ({ needsTexFiles: async () => null }));

import { openArticle } from '../lib/article.tauri';
import { fileIn } from '../lib/projectFile';
import { workspace } from '../lib/workspace';
import { useArticle } from './useArticle';

/** The builds begun: each project, with how its build ends. */
let builds: { of: string; ends: (src: string) => void; fails: () => void }[] = [];
const begun = () => builds.map((b) => b.of).join('');

beforeEach(() => {
  cells = [];
  builds = [];
  vi.mocked(openArticle).mockImplementation(
    ({ rootId }) =>
      new Promise((ends, fails) => {
        builds.push({ of: rootId, ends: (src) => ends({ src, anchors: [] }), fails });
      }),
  );
});

/** The hook as the window shows it with `rootId` open: rendered again for what a render set. */
function render(rootId: string) {
  next = 0;
  // eslint-disable-next-line react-hooks/rules-of-hooks -- on the react above
  useArticle(rootId);
  next = 0;
  // eslint-disable-next-line react-hooks/rules-of-hooks -- on the react above
  return useArticle(rootId);
}
const settle = () => new Promise((done) => setTimeout(done, 1));
async function load(rootId: string) {
  workspace.setProject({ root: `/${rootId}`, rootId, watched: true });
  void render(rootId).load(fileIn(rootId, 'main.tex'), 's');
  await settle();
}

it('a project opened during a load has its own', async () => {
  await load('a');
  expect(render('a').loading).toBe(true);
  expect(render('b').loading).toBe(false);
  await load('b');
  expect(begun()).toBe('ab');
  builds[0].ends('of a');
  await settle();
  expect(render('b')).toMatchObject({ loading: true, src: null });
  builds[1].ends('of b');
  await settle();
  expect(render('b')).toMatchObject({ loading: false, src: 'of b' });
});

it.each(['ends', 'fails'] as const)('one opened again builds once its first %s', async (how) => {
  for (const rootId of ['a', 'b', 'a', 'b', 'a']) await load(rootId);
  expect(begun()).toBe('ab');
  builds[0][how]('first');
  await settle();
  expect(begun()).toBe('aba');
  expect(render('a')).toMatchObject({ loading: true, src: null, error: null });
  builds[2].ends('second');
  await settle();
  expect(render('a')).toMatchObject({ loading: false, src: 'second' });
});
