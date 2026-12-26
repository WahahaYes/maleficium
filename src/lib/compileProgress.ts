// compileProgress.ts — where a running compile is, in words.

import type { Progress } from './generated/api';

function phaseText(p: Progress): string | null {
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
export function progressLabel(p: Progress): string | null {
  const parts: string[] = [];
  if (p.firstCompile) parts.push('first compile');
  const phase = phaseText(p);
  if (phase) parts.push(phase);
  if (p.fetched > 0) {
    parts.push(`${p.fetched} downloaded` + (p.file ? ` (${p.file})` : ''));
  }
  return parts.length ? parts.join(' · ') : null;
}
