import { describe, expect, it } from 'vitest';
import {
  canAddPackage,
  compileLogText,
  describeFinding,
  describeMissing,
  failureLine,
  offlineBadge,
  type CompileResult,
} from './compile';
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

describe('offlineBadge', () => {
  it('reads the three headline states the way the badge shows them', () => {
    expect(offlineBadge({ state: 'ready', needs: [], missing: null }).label).toBe('Ready offline');
    expect(
      offlineBadge({
        state: 'needs-network',
        needs: ['booktabs.sty'],
        missing: { file: 'booktabs.sty', reason: 'not-cached' },
      }).label,
    ).toBe('Needs network for: booktabs.sty');
    const biber = offlineBadge({
      state: 'needs-tool',
      needs: ['biber'],
      missing: { file: 'biber', reason: 'external-tool' },
    });
    expect(biber.label).toBe('Needs biber');
    expect(biber.title).toContain('backend=bibtex');
  });

  it('tones blocked as an error and unverified as neutral', () => {
    expect(offlineBadge({ state: 'blocked', needs: ['x.sty'], missing: null }).tone).toBe('error');
    expect(offlineBadge({ state: 'unverified', needs: [], missing: null }).tone).toBe('neutral');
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

describe('describeFinding', () => {
  it('names the dependency and where the document asks for it', () => {
    expect(
      describeFinding({ kind: 'not-in-bundle', name: 'nopkga.sty', path: 'main.tex', line: 2 }),
    ).toBe(
      'nopkga.sty is not in the TeX bundle: add it to your project folder next to your main file (main.tex:2).',
    );
    const biber = describeFinding({
      kind: 'external-tool',
      name: 'biber',
      path: 'main.tex',
      line: 3,
      suggestion: '\\usepackage[backend=bibtex]{biblatex} compiles from the bundle alone',
    });
    expect(biber).toContain('backend=bibtex');
    expect(
      describeFinding({ kind: 'shell-escape', name: 'minted', path: 'a.tex', line: 1 }),
    ).toContain('shell escape');
    expect(
      describeFinding({ kind: 'system-font', name: 'Nope', path: 'a.tex', line: 4 }),
    ).toContain('"Nope"');
  });
});

describe('compileLogText and failureLine', () => {
  const run = (over: Partial<CompileResult>): CompileResult => ({
    ok: false,
    pdfUrl: null,
    log: '',
    failure: 'engine-error',
    missing: null,
    approvals: [],
    ...over,
  });
  const SENTENCE =
    'maleficium-interactive.sty is not in the TeX bundle: add it to your project folder next to your main file.';

  it('says a missing package once when the log already carries the sentence', () => {
    const r = run({
      log: SENTENCE,
      missing: { file: 'maleficium-interactive.sty', reason: 'not-in-bundle' },
    });
    expect(compileLogText(r, 'main.tex')).toBe(SENTENCE);
    expect(failureLine(r)).toBe('compile failed');
  });

  it('leads a failed log that lacks the sentence with it', () => {
    const r = run({
      log: 'bundled tectonic failed: no network',
      missing: { file: 'booktabs.sty', reason: 'not-cached' },
    });
    expect(compileLogText(r, 'main.tex')).toBe(
      `${describeMissing({ file: 'booktabs.sty', reason: 'not-cached' })}\nbundled tectonic failed: no network`,
    );
    expect(failureLine(r)).toBe('bundled tectonic failed: no network');
  });

  it('shows the log alone when nothing is missing', () => {
    const r = run({ log: 'bundled tectonic failed: boom' });
    expect(compileLogText(r, 'main.tex')).toBe('bundled tectonic failed: boom');
    expect(failureLine(r)).toBe('bundled tectonic failed: boom');
  });

  it('keeps the sentence ahead of a successful compile', () => {
    const r = run({
      ok: true,
      pdfUrl: '/tmp/main.pdf',
      failure: null,
      missing: { reason: 'bundle-changed' },
    });
    expect(compileLogText(r, 'main.tex')).toBe(
      `${describeMissing({ reason: 'bundle-changed' })}\ncompiled main.tex`,
    );
  });
});
