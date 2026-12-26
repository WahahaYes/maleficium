import { describe, expect, it } from 'vitest';
import { canAddPackage, compileLogText, describeMissing } from './compile';
import type { CompileOutcome } from './generated/api';
import type { MissingReason } from './generated/structure';

const REASONS: MissingReason[] = [
  'not-cached',
  'fetch-failed',
  'not-in-bundle',
  'bundle-unreachable',
  'bundle-invalid',
  'cache-empty',
  'bundle-changed',
  'system-font',
  'external-tool',
  'shell-escape-required',
];

describe('describeMissing', () => {
  it('names the file for every file-bearing reason', () => {
    for (const reason of REASONS) {
      const text = describeMissing({ file: 'booktabs.sty', reason });
      expect(text.length).toBeGreaterThan(0);
      if (!reason.startsWith('bundle-') && reason !== 'cache-empty') {
        expect(text, reason).toContain('booktabs.sty');
      }
    }
  });

  it('tells apart fixable-by-network from not-fixable-by-network', () => {
    expect(describeMissing({ file: 'x.sty', reason: 'not-in-bundle' })).toMatch(
      /add it to your project folder/,
    );
    expect(describeMissing({ file: 'x.sty', reason: 'not-cached' })).toMatch(/network/);
    expect(describeMissing({ reason: 'cache-empty' })).toMatch(/needs network/);
  });

  it('steers biber users to the bundled bibtex backend', () => {
    expect(describeMissing({ file: 'biber', reason: 'external-tool' })).toContain('backend=bibtex');
    expect(describeMissing({ file: 'pygmentize', reason: 'external-tool' })).not.toContain(
      'bibtex',
    );
  });
});

describe('describeMissing', () => {
  it('tells the author to put a package the bundle lacks in the project folder', () => {
    expect(describeMissing({ file: 'maleficium-interactive.sty', reason: 'not-in-bundle' })).toBe(
      'maleficium-interactive.sty is not in the TeX bundle: add it to your project folder next to your main file.',
    );
  });

  it('offers to add only the package the app carries, when the bundle lacks it', () => {
    expect(canAddPackage('not-in-bundle', 'maleficium-interactive.sty')).toBe(true);
    expect(canAddPackage('not-in-bundle', 'myclass.cls')).toBe(false);
    expect(canAddPackage('not-cached', 'maleficium-interactive.sty')).toBe(false);
    expect(canAddPackage('not-in-bundle', null)).toBe(false);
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
  const SENTENCE =
    'maleficium-interactive.sty is not in the TeX bundle: add it to your project folder next to your main file.';

  it('says a missing package once when the log already carries the sentence', () => {
    const r = run({
      message: SENTENCE,
      missing: { file: 'maleficium-interactive.sty', reason: 'not-in-bundle' },
    });
    expect(compileLogText(r, 'main.tex')).toBe(SENTENCE);
  });

  it('leads a failed log that lacks the sentence with it', () => {
    const r = run({
      message: 'bundled tectonic failed: no network',
      missing: { file: 'booktabs.sty', reason: 'not-cached' },
    });
    expect(compileLogText(r, 'main.tex')).toBe(
      `${describeMissing({ file: 'booktabs.sty', reason: 'not-cached' })}\nbundled tectonic failed: no network`,
    );
  });

  it('shows the log alone when nothing is missing', () => {
    const r = run({ message: 'bundled tectonic failed: boom' });
    expect(compileLogText(r, 'main.tex')).toBe('bundled tectonic failed: boom');
  });

  it('keeps the sentence ahead of a successful compile', () => {
    const r = run({
      status: 'success',
      pdfPath: '/tmp/main.pdf',
      failure: null,
      missing: { reason: 'bundle-changed' },
    });
    expect(compileLogText(r, 'main.tex')).toBe(
      `${describeMissing({ reason: 'bundle-changed' })}\ncompiled main.tex`,
    );
  });

  it('names the main file of a clean run, and says when the engine did not start', () => {
    const good = run({ status: 'success', failure: null, pdfPath: '/tmp/out.pdf' });
    expect(compileLogText(good, 'chapters/thesis.tex')).toBe('compiled chapters/thesis.tex');
    const dead = run({ failure: 'spawn-failed', message: 'no engine' });
    expect(compileLogText(dead, 'main.tex')).toBe('no engine (engine sidecar failed to start)');
  });
});
