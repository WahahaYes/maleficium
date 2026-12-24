// compileProgress.ts — where a running compile is, folded from the signals
// its lines carry.

import type { CompilePhase as EnginePhase, LineSignal } from './generated/structure';

export type CompileProgress = {
  phase: EnginePhase | null;
  detail: string | null;
  /** TeX passes so far. */
  pass: number;
  /** Files fetched so far, and the latest one. */
  downloads: number;
  current: string | null;
  /** Nothing was cached: this compile downloads the TeX support files. */
  firstCompile: boolean;
};

export const IDLE_PROGRESS: CompileProgress = {
  phase: null,
  detail: null,
  pass: 0,
  downloads: 0,
  current: null,
  firstCompile: false,
};

export function foldProgress(p: CompileProgress, s: LineSignal): CompileProgress {
  if (s.kind === 'fetch') {
    return s.outcome === 'fetched' ? { ...p, downloads: p.downloads + 1, current: s.file } : p;
  }
  if (s.phase === 'first-compile') return { ...p, firstCompile: true };
  return {
    ...p,
    phase: s.phase,
    detail: s.detail ?? null,
    pass: s.phase === 'tex' ? p.pass + 1 : p.pass,
  };
}

function phaseText(p: CompileProgress): string | null {
  switch (p.phase) {
    case null:
    case 'first-compile':
      return null;
    case 'connect':
      return 'connecting';
    case 'format':
      return 'format';
    case 'tex':
      return `TeX pass ${p.pass}` + (p.detail ? ` (${p.detail})` : '');
    case 'bibliography':
      return p.detail ?? 'bibtex';
    case 'xdvipdfmx':
      return 'PDF';
    case 'writing':
      return `writing ${p.detail ?? 'output'}`;
  }
}

/**
 * One short status-bar line for a running compile, most telling first (it
 * truncates from the end), or null before any signal.
 */
export function progressLabel(p: CompileProgress): string | null {
  const parts: string[] = [];
  if (p.firstCompile) parts.push('first compile');
  const phase = phaseText(p);
  if (phase) parts.push(phase);
  if (p.downloads > 0) {
    parts.push(`${p.downloads} downloaded` + (p.current ? ` (${p.current})` : ''));
  }
  return parts.length ? parts.join(' · ') : null;
}
