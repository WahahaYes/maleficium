// logView.ts — what the log panel shows of the session's log: the entries
// held, the filter, and the rows drawn.

import { canAddPackage } from './compile';
import type { CompileWhat, KindName, LogEntry } from './generated/api';
import type { Diagnostic } from './generated/structure';

/** How many entries the window holds, as many as the session does. */
export const LOG_HELD = 1000;
/** How many lines the panel draws: a compile's problems are one each. */
const LINES_DRAWN = 500;

/**
 * `held` with `more`, by `seq`: an entry can come twice, and late. Another
 * entry under a `seq` that is held is of a new session, which numbers its own
 * from 1: the old session's entries go.
 */
export function addEntries(held: readonly LogEntry[], more: readonly LogEntry[]): LogEntry[] {
  const bySeq = new Map(held.map((e) => [e.seq, e]));
  if (more.some((e) => (bySeq.get(e.seq) ?? e).at !== e.at)) bySeq.clear();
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
      (f.allProjects || e.root === (root ?? undefined)) &&
      (f.kind === 'all' || e.kind.type === f.kind) &&
      (!f.agentOnly || e.actor === 'agent') &&
      (!f.troubleOnly || e.level !== 'info' || !!finishOf(e)?.problems.length),
  );
}

/** The newest of `entries` that fit the lines drawn, the newest one always. */
export function drawn(entries: readonly LogEntry[]): readonly LogEntry[] {
  let lines = 0;
  let from = entries.length;
  while (from > 0) {
    lines += 1 + (finishOf(entries[from - 1])?.problems.length ?? 0);
    if (lines > LINES_DRAWN && from < entries.length) break;
    from--;
  }
  return entries.slice(from);
}

/** Where `p` is in the open project `root`; null when it cannot be opened there. */
export function placeOf(e: LogEntry, p: Diagnostic, root: string | null): string | null {
  return e.root === root && !p.external ? (p.path ?? null) : null;
}

/**
 * The `seq` of the compile that offers to add the package the app carries:
 * the project's latest to lack it, unless its main file compiled again since.
 */
export function offersPackage(entries: readonly LogEntry[], root: string | null): number | null {
  const again = new Set<string | undefined>();
  for (const e of [...entries].reverse()) {
    const finish = finishOf(e);
    if (e.root !== root || e.kind.type !== 'compile' || !finish) continue;
    if (finish.status === 'cancelled' || again.has(e.kind.main)) continue;
    if (finish.missing && canAddPackage(finish.missing.reason, finish.missing.file)) return e.seq;
    again.add(e.kind.main);
  }
  return null;
}
