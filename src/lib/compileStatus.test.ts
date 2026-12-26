import { expect, it } from 'vitest';
import type { JobState, Progress } from './generated/api';
import { progressLabel, statusLine } from './compileStatus';
import { compileOf } from './session';

const NONE: Progress = { firstCompile: false, phase: null, pass: 0, fetched: 0, fetchFailed: 0 };

it.each<[string, Partial<Progress>, string | null]>([
  ['nothing before the engine tells', {}, null],
  ['no failed download', { fetchFailed: 1 }, null],
  ['the online attempt', { phase: 'connect' }, 'connecting'],
  [
    'a cold compile',
    { firstCompile: true, phase: 'format', fetched: 2, file: 'latex.ltx' },
    'first compile · format · 2 downloaded (latex.ltx)',
  ],
  ['a TeX pass', { phase: 'tex', pass: 1 }, 'TeX pass 1'],
  [
    'a rerun with its reason',
    { phase: 'tex', pass: 2, detail: 'bibtex was run' },
    'TeX pass 2 (bibtex was run)',
  ],
  ['the file it writes', { phase: 'writing', pass: 2, detail: 'main.pdf' }, 'writing main.pdf'],
])('the status bar shows %s', (_, progress, label) => {
  expect(progressLabel({ ...NONE, ...progress })).toBe(label);
});

const waiting: JobState = { type: 'waiting' };
const running: JobState = { type: 'running', sinceMs: 7 };
it.each<[string, JobState[], number, string, number | null]>([
  ['a compile that waits, with no time', [waiting], 2, 'waiting for another compile to end', null],
  ['the one that runs, before one that waits', [waiting, running], 2, 'main.tex', 7],
  ['what was said since, beside the time', [running], 0, 'saved', 7],
])('the status line shows %s', (_, states, at, message, since) => {
  const compiles = states.map((state, n) => ({
    job: {
      id: `j${n}`,
      kind: 'compile' as const,
      main: 'main.tex',
      actor: 'agent' as const,
      prechecks: [],
      progress: NONE,
      state,
    },
    rev: n,
    at,
    lines: [],
  }));
  const { job, at: jobAt } = compileOf({ compiles }, 'main.tex')!;
  const said = { said: 'saved', saidAt: 1 };
  const line = statusLine({ starting: false, job, jobAt, ...said });
  expect(line).toEqual({ phase: 'compiling', since, message });
});
