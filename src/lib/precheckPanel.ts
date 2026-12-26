// precheckPanel.ts — when the pre-compile panel opens on its own.
//
// It pops after a compile the user started whose findings differ from the set
// last shown for that target, and never once the user has turned the popup off.
// The status-bar chip opens it regardless.

import type { Finding } from './generated/structure';

/** A compile's pre-compile findings; `path`s are relative to `rootPath`. */
export interface PrecheckFindings {
  /** The main file it compiles. */
  target: string;
  rootPath: string;
  findings: Finding[];
}

/** Order-free identity of a finding set; empty for no findings. */
export function findingsKey(findings: readonly Finding[]): string {
  return findings
    .map((f) => `${f.kind}|${f.name}|${f.path}|${f.line}`)
    .sort()
    .join('\n');
}

export interface PopInput {
  /** The popup setting. */
  enabled: boolean;
  key: string;
  /** Key last shown for this target, if any. */
  lastShown: string | undefined;
}

export function shouldPop(i: PopInput): boolean {
  return i.enabled && i.key !== '' && i.key !== i.lastShown;
}
