import { expect, it } from 'vitest';
import type { JobInfo, JobState, OutputStamp, SessionEvent } from './generated/api';
import { decideExternal } from './externalChange';
import { previewOf } from './preview-bus';
import { LINES_KEPT, reduceSession, type SessionState } from './session';

const rootId = 'r1';
const after = (...events: Parameters<typeof reduceSession>[1][]): SessionState =>
  events.reduce<SessionState>((s, e, n) => reduceSession(s, e, n + 1), new Map());
const changed = (rel: string, change: 'create' | 'modify' | 'delete'): SessionEvent => ({
  event: 'filesChanged',
  rootId,
  changes: [{ rel, change }],
  origin: 'external',
});
const output = (main: string, stamp: OutputStamp | null, of = rootId): SessionEvent => ({
  event: 'outputChanged',
  rootId: of,
  main,
  stamp,
});

it.each([
  ['reloads a clean buffer', { value: 'a', dirty: false, disk: 'a' }, 'reload'],
  ['raises the conflict of a dirty one', { value: 'mine', dirty: true, disk: 'a' }, 'conflict'],
])('a changed file %s', (_, buffer, action) => {
  const state = after(changed('main.tex', 'modify'));
  const buffers = new Map([['main.tex', buffer]]);
  const decided = [...state.get(rootId)!.changed.keys()].map((rel) =>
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
  expect([...after(...heard).get(rootId)!.changed]).toEqual(['a.tex', 'b.tex']);
  expect(after(...heard, { event: 'changesSeen', rootId }).get(rootId)!.changed.size).toBe(0);
  // One that names no file means any may have changed.
  const missed: SessionEvent = { event: 'filesChanged', rootId, changes: [], origin: 'external' };
  expect(after(missed, ...heard).get(rootId)!.missed).toBe(true);
  expect(after(missed, { event: 'changesSeen', rootId }).get(rootId)!.missed).toBe(false);
});

it('holds the newest main file of each open project, in whatever order they come', () => {
  const main = (rel: string, rev: number): SessionEvent => ({
    event: 'mainChanged',
    rootId,
    main: { rel, source: 'scan', candidates: [], rev },
  });
  const heard = after(main('main.tex', 2), main('answered late.tex', 1));
  expect(heard.get(rootId)!.main!.rel).toBe('main.tex');
  expect(reduceSession(heard, { event: 'projectClosed', rootId }, 9).size).toBe(0);
});

const line = (job: string, text: string): SessionEvent => ({ event: 'jobLine', rootId, job, text });
const running: JobState = { type: 'running', sinceMs: 7 };
const ended: JobState = {
  type: 'ended',
  outcome: {
    kind: 'compile',
    status: 'success',
    failure: null,
    message: '',
    missing: null,
    diagnostics: [],
    truncated: 0,
    pdfPath: '/out/main.pdf',
  },
};
const compile = (id: string, state: JobState, main = 'main.tex'): JobInfo => ({
  id,
  kind: 'compile',
  main,
  actor: 'agent',
  prechecks: [],
  progress: { phase: null, pass: 0 },
  state,
});
const job = (rev: number, ...of: Parameters<typeof compile>): SessionEvent => ({
  event: 'job',
  rootId,
  rev,
  job: compile(...of),
});
const read = (rev: number, ...compiles: JobInfo[]) =>
  ({ event: 'compilesRead', rootId, rev, compiles }) as const;

it.each<[string, Parameters<typeof reduceSession>[1][], string[]]>([
  [
    'the last that ended of each main file',
    [job(1, 'j1', ended), job(2, 'j2', ended, 'b.tex'), job(3, 'j3', ended)],
    ['j2 ended', 'j3 ended'],
  ],
  [
    'one that runs beside the last that ended',
    [job(1, 'j1', ended), job(2, 'j2', running)],
    ['j1 ended', 'j2 running'],
  ],
  [
    'what an event told before the older list came',
    [job(2, 'j1', running), job(3, 'j1', ended), read(2, compile('j1', running))],
    ['j1 ended'],
  ],
  [
    'the list over the events it is newer than, before and after it',
    [job(1, 'j1', running), read(4, compile('j2', ended)), job(2, 'j1', ended)],
    ['j2 ended'],
  ],
  [
    'the newest list, though an older one comes after it',
    [read(4, compile('j2', ended)), read(1, compile('j1', running))],
    ['j2 ended'],
  ],
  [
    'nothing of a project that closed, and what is read once it is open again',
    [
      job(1, 'j1', running),
      { event: 'projectClosed', rootId },
      read(5, compile('j2', { type: 'waiting' })),
    ],
    ['j2 waiting'],
  ],
])('holds of the compiles %s', (_, events, held) => {
  const { compiles } = after(...events).get(rootId)!;
  expect(compiles.map((c) => `${c.job.id} ${c.job.state.type}`).sort()).toEqual(held);
});

it('keeps the last lines of each compile it holds, and when it was heard of', () => {
  const many = Array.from({ length: LINES_KEPT + 5 }, (_, n) => line('j1', `${n}`));
  const { compiles } = after(
    job(1, 'j1', running),
    job(2, 'j2', running, 'b.tex'),
    ...many,
    line('j2', 'beside'),
    job(3, 'j1', ended),
    read(3, compile('j1', ended), compile('j2', running, 'b.tex')),
  ).get(rootId)!;
  const [{ lines }, beside] = compiles;
  expect([lines.length, lines[0], beside.lines, beside.at]).toEqual([
    LINES_KEPT,
    '5',
    ['beside'],
    2,
  ]);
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
  const source = { rootId, rootPath: '/p', mainRel: 'main.tex' };
  const before = after(output('main.tex', first));
  const shown = previewOf(before.get(rootId)?.outputs, source);
  expect(shown).toMatchObject({ source, pdfUrl: '/out/main.pdf' });
  const now = previewOf(reduceSession(before, event, 9).get(rootId)?.outputs, source);
  if (then === 'reloads') expect(now!.stamp).not.toBe(shown!.stamp);
  else expect(now).toEqual(then === 'stays' ? shown : null);
});
