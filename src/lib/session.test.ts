import { expect, it } from 'vitest';
import type { JobUpdate, SessionEvent } from './generated/api';
import { decideExternal } from './externalChange';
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
const line: JobUpdate = { type: 'line', stream: 'stdout', text: 'x' };
const done: JobUpdate = {
  type: 'done',
  kind: 'export',
  status: 'success',
  message: '',
  exported: null,
};
const job = (id: string, update: JobUpdate): SessionEvent => ({
  event: 'job',
  job: id,
  kind: 'bundle',
  root,
  main: 'main.tex',
  actor: 'user',
  update,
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

it('holds the projects with their main file and job', () => {
  const opened: SessionEvent = { event: 'projectOpened', root, path: '/p' };
  const main: SessionEvent = { event: 'mainChanged', root, main: 'main.tex' };
  const running = after(opened, main, job('job-1', line));
  expect(running.get(root)).toMatchObject({
    main: 'main.tex',
    job: { id: 'job-1', running: true },
  });
  expect(reduceSession(running, job('job-1', line))).toBe(running);
  expect(reduceSession(running, job('job-2', done))).toBe(running);
  const ended = reduceSession(running, job('job-1', done));
  expect(ended.get(root)!.job).toMatchObject({ id: 'job-1', running: false });
  expect(reduceSession(ended, { event: 'projectClosed', root }).size).toBe(0);
});
