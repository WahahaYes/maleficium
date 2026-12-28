// logView.ts — what the log panel shows of the session's log.

import { canAddPackage } from './compile';
import type { CompileWhat, KindName, LogEntry } from './generated/api';

/** How many entries the window holds, as many as the session does. */
export const LOG_HELD = 1000;

/** `held` with `more`, by `seq`: an entry can come twice, and late. */
export function addEntries(held: readonly LogEntry[], more: readonly LogEntry[]): LogEntry[] {
  const bySeq = new Map(held.map((e) => [e.seq, e]));
  for (const e of more) bySeq.set(e.seq, e);
  return [...bySeq.values()].sort((a, b) => a.seq - b.seq).slice(-LOG_HELD);
}

export interface LogFilter {
  kind: 'all' | Exclude<KindName, 'session'>;
  agentOnly: boolean;
  /** Errors and warnings only, a compile's own included. */
  troubleOnly: boolean;
  /** Every project's entries and those about none, not just the open one's. */
  allProjects: boolean;
}

type Finish = Extract<CompileWhat, { type: 'finished' }>;

/** How the compile an entry is about ended; null for any other entry. */
export function finishOf(e: LogEntry): Finish | null {
  return e.kind.type === 'compile' && e.kind.what.type === 'finished' ? e.kind.what : null;
}

export function filterLog(
  entries: readonly LogEntry[],
  f: LogFilter,
  root: string | null,
): LogEntry[] {
  return entries.filter(
    (e) =>
      (f.allProjects || e.rootId === (root ?? undefined)) &&
      (f.kind === 'all' || e.kind.type === f.kind) &&
      (!f.agentOnly || e.actor === 'agent') &&
      (!f.troubleOnly || e.level !== 'info' || !!finishOf(e)?.problems.length),
  );
}

/**
 * The `seq` of the project's latest compile to end, when it lacks the package
 * the app carries: that one offers to add it.
 */
export function offersPackage(entries: readonly LogEntry[], root: string | null): number | null {
  const last = [...entries].reverse().find((e) => e.rootId === root && finishOf(e));
  const missing = last && finishOf(last)?.missing;
  return missing && canAddPackage(missing.reason, missing.file) ? last.seq : null;
}
