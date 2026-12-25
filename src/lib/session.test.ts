import { expect, it } from 'vitest';
import type { JobKind, OutputStamp, SessionEvent } from './generated/api';
import { decideExternal } from './externalChange';
import { previewOf } from './preview-bus';
import { LINES_KEPT, reduceSession, type SessionState } from './session';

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

it('keeps each changed file until the window has looked', () => {
  const heard = [
    changed('a.tex', 'delete'),
    changed('b.tex', 'modify'),
    changed('a.tex', 'create'),
  ];
  expect([...after(...heard).get(root)!.changed]).toEqual(['a.tex', 'b.tex']);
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

const line = (job: string, text: string, of = root, kind: JobKind = 'compile'): SessionEvent => ({
  event: 'job',
  job,
  kind,
  root: of,
  main: 'main.tex',
  actor: 'user',
  update: { type: 'line', stream: 'stderr', text },
});

it('keeps the last lines of the newest compile of each project', () => {
  const heard = after(
    line('j1', 'old'),
    line('j2', 'new'),
    line('j1', 'late'),
    line('j3', 'page', root, 'bundle'),
    line('j4', 'theirs', 'r2'),
  );
  expect(heard.get(root)!.transcript).toMatchObject({ job: 'j2', lines: ['new'] });
  expect(heard.get('r2')!.transcript).toMatchObject({ job: 'j4', lines: ['theirs'] });
  const many = Array.from({ length: LINES_KEPT + 5 }, (_, n) => line('j1', `${n}`));
  const { lines } = after(...many).get(root)!.transcript!;
  expect([lines.length, lines[0]]).toEqual([LINES_KEPT, '5']);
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
  const shown = previewOf(before.get(root)?.outputs, source);
  expect(shown).toMatchObject({ source, pdfUrl: '/out/main.pdf' });
  const now = previewOf(reduceSession(before, event).get(root)?.outputs, source);
  if (then === 'reloads') expect(now!.stamp).not.toBe(shown!.stamp);
  else expect(now).toEqual(then === 'stays' ? shown : null);
});
