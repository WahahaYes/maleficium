import { expect, it } from 'vitest';
import type { Progress } from './generated/api';
import { progressLabel } from './compileProgress';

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
