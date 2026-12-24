import { expect, it } from 'vitest';
import type { OutputStamp, SessionEvent } from './generated/api';
import { decideExternal } from './externalChange';
import { previewOf } from './preview-bus';
import { reduceSession, type SessionState } from './session';

const root = 'r1';
const after = (...events: Parameters<typeof reduceSession>[1][]): SessionState =>
  events.reduce(reduceSession, new Map());
const changed = (rel: string, change: 'create' | 'modify' | 'delete'): SessionEvent => ({
  event: 'filesChanged',
  root,
  changes: [{ rel, change }],
  origin: 'external',
});
const output = (main: string, stamp: OutputStamp | null, of = root): SessionEvent => ({
  event: 'outputChanged',
  root: of,
  main,
  stamp,
});

it.each([
  ['reloads a clean buffer', { value: 'a', dirty: false, disk: 'a' }, 'reload'],
  ['raises the conflict of a dirty one', { value: 'mine', dirty: true, disk: 'a' }, 'conflict'],
])('a changed file %s', (_, buffer, action) => {
  const state = after(changed('main.tex', 'modify'));
  const buffers = new Map([['main.tex', buffer]]);
  const decided = [...state.get(root)!.changed.keys()].map((rel) =>
    decideExternal(buffers.get(rel)!, 'theirs'),
  );
  expect(decided).toEqual([action]);
});

it('keeps each changed file, as it last changed, until the window has looked', () => {
  const heard = [
    changed('a.tex', 'delete'),
    changed('b.tex', 'modify'),
    changed('a.tex', 'create'),
  ];
  expect([...after(...heard).get(root)!.changed]).toEqual([
    ['a.tex', 'create'],
    ['b.tex', 'modify'],
  ]);
  expect(after(...heard, { event: 'changesSeen', root }).get(root)!.changed.size).toBe(0);
  // One that names no file means any may have changed.
  const missed: SessionEvent = { event: 'filesChanged', root, changes: [], origin: 'external' };
  expect(after(missed, ...heard).get(root)!.missed).toBe(true);
  expect(after(missed, { event: 'changesSeen', root }).get(root)!.missed).toBe(false);
});

it('holds the projects with the main file chosen', () => {
  const chosen = after(
    { event: 'projectOpened', root, path: '/p' },
    { event: 'mainChanged', root, main: 'main.tex' },
  );
  expect(chosen.get(root)!.main).toBe('main.tex');
  expect(reduceSession(chosen, { event: 'projectClosed', root }).size).toBe(0);
});

const first: OutputStamp = { path: '/out/main.pdf', mtimeMs: 1, bytes: 10 };
const second: OutputStamp = { ...first, mtimeMs: 2 };

it.each<[string, SessionEvent, 'stays' | 'reloads' | 'empties']>([
  ['a new pdf of its main file', output('main.tex', second), 'reloads'],
  ['a compile that left its pdf as it was', output('main.tex', { ...first }), 'stays'],
  ['its outputs cleaned', output('main.tex', null), 'empties'],
  ['a pdf of another main file', output('other.tex', second), 'stays'],
  ['a pdf of another project', output('main.tex', second, 'r2'), 'stays'],
])('the preview hears of %s', (_, event, then) => {
  const source = { rootId: root, rootPath: '/p', mainRel: 'main.tex' };
  const before = after(output('main.tex', first));
  const shown = previewOf(before, source);
  expect(shown).toMatchObject({ source, pdfUrl: '/out/main.pdf' });
  const now = previewOf(reduceSession(before, event), source);
  if (then === 'reloads') expect(now!.stamp).not.toBe(shown!.stamp);
  else expect(now).toEqual(then === 'stays' ? shown : null);
});
