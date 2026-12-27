import { expect, it } from 'vitest';
import type { CompileWhat, LogEntry } from './generated/api';
import type { Diagnostic, MissingDependency } from './generated/structure';
import {
  addEntries,
  filterLog,
  finishOf,
  LOG_HELD,
  offersPackage,
  type LogFilter,
} from './logView';

const saved = (seq: number, more: Partial<LogEntry> = {}): LogEntry => ({
  seq,
  at: seq,
  level: 'info',
  actor: 'user',
  rootId: 'r1',
  kind: { type: 'file', op: { type: 'saved' }, rels: ['a.tex'] },
  message: `${seq}`,
  ...more,
});
const problem: Diagnostic = {
  path: 'sec/a.tex',
  line: 3,
  message: 'Overfull',
  severity: 'warning',
  external: false,
};
const finished = (
  seq: number,
  how: Partial<Extract<CompileWhat, { type: 'finished' }>> = {},
  more: Partial<LogEntry> = {},
): LogEntry =>
  saved(seq, {
    kind: {
      type: 'compile',
      job: `j${seq}`,
      main: 'main.tex',
      what: { type: 'finished', status: 'success', secs: 1, problems: [], more: 0, ...how },
    },
    ...more,
  });
const seqs = (entries: readonly LogEntry[]) => entries.map((e) => e.seq);

it('holds each entry once, in order, however it came', () => {
  const live = [3, 5, 4].reduce((held, seq) => addEntries(held, [saved(seq)]), [] as LogEntry[]);
  expect(
    seqs(
      addEntries(
        live,
        [1, 2, 3, 4].map((n) => saved(n)),
      ),
    ),
  ).toEqual([1, 2, 3, 4, 5]);
  const full = Array.from({ length: LOG_HELD }, (_, n) => saved(n + 1));
  const held = addEntries(full, [saved(LOG_HELD + 1)]);
  expect([held.length, held[0].seq]).toEqual([LOG_HELD, 2]);
});

const mixed = [
  saved(1),
  saved(2, { rootId: 'r2' }),
  saved(3, { rootId: undefined }),
  saved(4, { actor: 'agent' }),
  saved(5, { level: 'error' }),
  finished(6, { problems: [problem] }),
  finished(7, {}, { actor: 'agent', level: 'warn' }),
];
const none: LogFilter = { kind: 'all', agentOnly: false, troubleOnly: false, allProjects: false };

it.each<[string, Partial<LogFilter>, number[]]>([
  ['the open project alone', {}, [1, 4, 5, 6, 7]],
  ['every project', { allProjects: true }, [1, 2, 3, 4, 5, 6, 7]],
  ['one kind', { kind: 'compile' }, [6, 7]],
  ['what agents did', { agentOnly: true }, [4, 7]],
  ['errors and warnings, a compile’s own too', { troubleOnly: true }, [5, 6, 7]],
  ['all of them at once', { kind: 'file', agentOnly: true, allProjects: true }, [4]],
])('shows %s', (_, filter, want) => {
  expect(seqs(filterLog(mixed, { ...none, ...filter }, 'r1'))).toEqual(want);
});

it('nests a compile’s problems under its end', () => {
  expect(finishOf(finished(1, { problems: [problem] }))!.problems).toEqual([problem]);
  expect(finishOf(saved(1))).toBeNull();
});

const missing: MissingDependency = { reason: 'not-in-bundle', file: 'maleficium-interactive.sty' };
const lacks = (seq: number) => finished(seq, { status: 'failed', missing }, { level: 'error' });

it.each<[string, LogEntry[], number | null]>([
  ['the latest compile when it lacks it', [lacks(1), lacks(2), saved(3)], 2],
  ['none once one ended without lacking it', [lacks(1), finished(2)], null],
  ['one whatever ended in another project', [lacks(1), finished(2, {}, { rootId: 'r2' })], 1],
  ['none for another package', [finished(1, { missing: { ...missing, file: 'x.sty' } })], null],
])('the package is offered by %s', (_, entries, seq) => {
  expect(offersPackage(entries, 'r1')).toBe(seq);
});
