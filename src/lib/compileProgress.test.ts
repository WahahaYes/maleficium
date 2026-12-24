import { describe, expect, it } from 'vitest';
import type { LineSignal } from './generated/structure';
import { foldProgress, IDLE_PROGRESS, progressLabel } from './compileProgress';

const fold = (signals: LineSignal[]) => signals.reduce(foldProgress, IDLE_PROGRESS);

describe('compile progress', () => {
  it('reads a cold compile as first-compile, phase and live download count', () => {
    const p = fold([
      { kind: 'phase', phase: 'first-compile' },
      { kind: 'fetch', file: 'tectonic-format-latex.tex', outcome: 'fetched' },
      { kind: 'phase', phase: 'format' },
      { kind: 'fetch', file: 'latex.ltx', outcome: 'fetched' },
    ]);
    expect(progressLabel(p)).toBe('first compile · format · 2 downloaded (latex.ltx)');
  });

  it('counts TeX passes with their rerun reasons', () => {
    const p = fold([
      { kind: 'phase', phase: 'tex' },
      { kind: 'phase', phase: 'bibliography', detail: 'bibtex' },
      { kind: 'phase', phase: 'tex', detail: 'bibtex was run' },
    ]);
    expect(progressLabel(p)).toBe('TeX pass 2 (bibtex was run)');
    expect(
      progressLabel(foldProgress(p, { kind: 'phase', phase: 'writing', detail: 'main.pdf' })),
    ).toBe('writing main.pdf');
  });

  it('ignores failed fetches in the count', () => {
    expect(progressLabel(fold([{ kind: 'fetch', file: 'x.sty', outcome: 'failed' }]))).toBeNull();
  });

  it('shows the online attempt while the engine is tried', () => {
    expect(progressLabel(fold([{ kind: 'phase', phase: 'connect' }]))).toBe('connecting');
  });

  it('replaces the attempt with the run’s own phases', () => {
    const p = fold([
      { kind: 'phase', phase: 'connect' },
      { kind: 'phase', phase: 'tex' },
    ]);
    expect(progressLabel(p)).toBe('TeX pass 1');
  });
});
