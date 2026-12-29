// logView.ts — what the log panel and the notices show of the session's log.

import { canAddPackage } from './compile';
import type { CompileWhat, LogEntry } from './generated/api';

/** How many entries the window holds, as many as the session does. */
export const LOG_HELD = 1000;

/** `held` with `more`, by `seq`: an entry can come twice, and late. */
export function addEntries(held: readonly LogEntry[], more: readonly LogEntry[]): LogEntry[] {
  const bySeq = new Map(held.map((e) => [e.seq, e]));
  for (const e of more) bySeq.set(e.seq, e);
  return [...bySeq.values()].sort((a, b) => a.seq - b.seq).slice(-LOG_HELD);
}

type Finish = Extract<CompileWhat, { type: 'finished' }>;

/** How the compile an entry is about ended; null for any other entry. */
export function finishOf(e: LogEntry): Finish | null {
  return e.kind.type === 'compile' && e.kind.what.type === 'finished' ? e.kind.what : null;
}

/** Whether an entry is about the open project, or about none. */
export const isAbout = (e: LogEntry, root: string | null) =>
  e.rootId === undefined || e.rootId === root;

/** The entry of the latest compile to end in the project, of `main` when it is given. */
export function lastCompile(
  entries: readonly LogEntry[],
  root: string | null,
  main?: string,
): LogEntry | undefined {
  const isIt = (e: LogEntry) =>
    e.rootId === root &&
    finishOf(e) !== null &&
    (main === undefined || (e.kind.type === 'compile' && e.kind.main === main));
  return [...entries].reverse().find(isIt);
}

/**
 * The `seq` of the project's latest compile to end, when it lacks the package
 * the app carries: that one offers to add it.
 */
export function offersPackage(entries: readonly LogEntry[], root: string | null): number | null {
  const last = lastCompile(entries, root);
  const missing = last && finishOf(last)?.missing;
  return missing && canAddPackage(missing.reason, missing.file) ? last.seq : null;
}

/** Whether Undo Delete takes back what an entry is about. */
export const isDelete = ({ kind, level }: LogEntry) =>
  kind.type === 'file' && kind.op.type === 'trashed' && level === 'info';

/** Whether an entry is about Maleficium being replaced by another version. */
export const isUpdate = ({ kind }: LogEntry) =>
  kind.type === 'session' && kind.what.type === 'updated';

/** Whether an entry is on show as a notice until it is closed. */
function isNotice(e: LogEntry): boolean {
  const { kind, level, actor } = e;
  if (actor === 'agent') return false;
  if (level === 'info') return isDelete(e);
  // The status bar says how a compile ended, its install included, and a
  // dialog asks about a conflict.
  return !(
    finishOf(e) ||
    (kind.type === 'session' && kind.what.type === 'texInstalled') ||
    (kind.type === 'file' && kind.op.type === 'conflict')
  );
}

/**
 * The notices on show once `e` is in the log. One that says the same gives way
 * to it, and so does the last delete to another delete or an undo. What an
 * update refuses needs no notice beside the update's.
 */
export function addNotice(shown: readonly LogEntry[], e: LogEntry): readonly LogEntry[] {
  if (shown.some((n) => isUpdate(n) && e.message.includes(n.message))) return shown;
  const { kind } = e;
  const trash = kind.type === 'file' && ['trashed', 'untrashed'].includes(kind.op.type);
  const rest = shown.filter((n) => n.message !== e.message && !(trash && isDelete(n)));
  return isNotice(e) ? [...rest, e] : rest;
}
