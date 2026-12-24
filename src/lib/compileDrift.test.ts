import { describe, expect, it } from 'vitest';
import { compileLogText, compileLogTitle, refusedOutcome } from './compile';
import type { CompileOutcome } from './generated/api';

const CLEAN_RUN: CompileOutcome = {
  ...refusedOutcome(''),
  status: 'success',
  failure: null,
  pdfPath: '/paper/out.pdf',
};

const DRIFTED_RUN: CompileOutcome = { ...CLEAN_RUN, missing: { reason: 'bundle-changed' } };

describe('bundle drift is loud', () => {
  it('leads the drifted run log with the mismatch warning', () => {
    const text = compileLogText(DRIFTED_RUN, 'main.tex');
    expect(text).toMatch(/may not match/i);
    expect(text).toContain('compiled main.tex');
    expect(text).not.toContain('/paper/out.pdf');
  });

  it('names the compiled main file, never the internal pdf path', () => {
    expect(compileLogText(CLEAN_RUN, 'main.tex')).toBe('compiled main.tex');
    expect(compileLogText(CLEAN_RUN, 'chapters/thesis.tex')).toBe('compiled chapters/thesis.tex');
    expect(compileLogText(CLEAN_RUN)).toBe('compiled');
  });

  it('keeps the failure message as the line', () => {
    const failed = refusedOutcome('bundled tectonic failed: boom');
    expect(compileLogText(failed, 'main.tex')).toBe('bundled tectonic failed: boom');
    const text = compileLogText({ ...failed, missing: { reason: 'bundle-changed' } }, 'main.tex');
    expect(text).toMatch(/may not match/i);
    expect(text).toContain('bundled tectonic failed: boom');
  });

  it('puts the pdf path in the tooltip only while its line shows', () => {
    const out = { text: 'compiled main.tex', pdfUrl: '/paper/out.pdf' };
    expect(compileLogTitle('compiled main.tex', out)).toBe('/paper/out.pdf');
    expect(compileLogTitle('saved main.tex', out)).toBeUndefined();
    expect(compileLogTitle('compiled main.tex', null)).toBeUndefined();
  });
});
