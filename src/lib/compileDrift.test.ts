import { describe, expect, it } from 'vitest';
import { compileLogText, compileLogTitle, missingLine, type CompileResult } from './compile';
import { emit } from './events';
import { parseEventLog, eventsFor, serializeEvent } from './eventlog';
import { setEventTransport, createLocalTransport, transport } from './event-transport';

const DRIFTED_RUN: CompileResult = {
  ok: true,
  pdfUrl: '/paper/out.pdf',
  log: '',
  failure: null,
  missing: { reason: 'bundle-changed' },
  approvals: [],
};

const CLEAN_RUN: CompileResult = {
  ok: true,
  pdfUrl: '/paper/out.pdf',
  log: '',
  failure: null,
  missing: null,
  approvals: [],
};

describe('bundle drift is loud', () => {
  it('ranks a drifted missing event as an error even beside a pdf', () => {
    const line = missingLine(DRIFTED_RUN.missing!, DRIFTED_RUN.ok);
    expect(line).not.toBeNull();
    expect(line!.kind).toBe('error');
    expect(line!.message).toMatch(/may not match/i);
    expect(missingLine({ file: 'x.sty', reason: 'not-cached' }, false)!.kind).toBe('error');
    expect(missingLine({ file: 'x.sty', reason: 'not-cached' }, true)!.kind).toBe('warn');
  });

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
    const failed: CompileResult = {
      ok: false,
      pdfUrl: null,
      log: 'bundled tectonic failed: boom',
      failure: 'engine-error',
      missing: null,
      approvals: [],
    };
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

  it('leaves a drifted run loud in the event log', () => {
    setEventTransport(createLocalTransport());
    try {
      const drift = missingLine(DRIFTED_RUN.missing!, DRIFTED_RUN.ok)!;
      emit({
        scope: 'compile',
        kind: drift.kind,
        actor: 'user',
        message: drift.message,
        event: {
          action: 'compile.missing',
          target: 'main.tex',
          file: null,
          reason: 'bundle-changed',
        },
      });
      const log = parseEventLog(transport().snapshot().map(serializeEvent).join(''));
      const missing = eventsFor(log, 'compile.missing');
      expect(missing).toHaveLength(1);
      expect(missing[0]!.kind).toBe('error');
      expect(missing[0]!.message).toMatch(/may not match/i);
    } finally {
      setEventTransport(createLocalTransport());
    }
  });

  it('leaves no drift trace for a clean run', () => {
    expect(missingLine(CLEAN_RUN.missing, CLEAN_RUN.ok)).toBeNull();
  });
});
