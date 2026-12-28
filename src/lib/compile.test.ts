import { describe, expect, it } from 'vitest';
import { canAddPackage, compileLogText } from './compile';
import type { CompileOutcome } from './generated/api';

describe('canAddPackage', () => {
  it('offers to add only the package the app carries, when the bundle lacks it', () => {
    expect(canAddPackage('not-in-bundle', 'maleficium-interactive.sty')).toBe(true);
    expect(canAddPackage('not-in-bundle', 'myclass.cls')).toBe(false);
    expect(canAddPackage('system-font', 'maleficium-interactive.sty')).toBe(false);
  });
});

describe('compileLogText', () => {
  const run = (over: Partial<CompileOutcome>): CompileOutcome => ({
    status: 'failed',
    failure: 'engine-error',
    message: '',
    missing: null,
    diagnostics: [],
    truncated: 0,
    pdfPath: null,
    ...over,
  });

  it('shows the message of a failed run as it is, whatever it lacked', () => {
    const message = 'biber is not installed: install it.';
    const r = run({ message, missing: { file: 'biber', reason: 'external-tool' } });
    expect(compileLogText(r, 'main.tex')).toBe(message);
  });

  it('names the main file of a clean run, and says when the engine did not start', () => {
    const good = run({ status: 'success', failure: null, pdfPath: '/tmp/out.pdf' });
    expect(compileLogText(good, 'chapters/thesis.tex')).toBe('compiled chapters/thesis.tex');
    const dead = run({ failure: 'spawn-failed', message: 'no engine' });
    expect(compileLogText(dead, 'main.tex')).toBe('no engine (engine sidecar failed to start)');
  });
});
