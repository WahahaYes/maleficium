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

/** What restores the file whose delete an entry is about. */
export const trashToken = ({ kind }: LogEntry) =>
  kind.type === 'file' && kind.op.type === 'trashed' ? kind.op.token : undefined;

/** Whether an entry is about Maleficium being replaced by another version. */
export const isUpdate = ({ kind }: LogEntry) =>
  kind.type === 'session' && kind.what.type === 'updated';

/** Whether an entry is on show as a notice until it is closed. */
function isNotice(e: LogEntry): boolean {
  const { kind, level, actor } = e;
  if (actor === 'agent') return false;
  if (level === 'info') return trashToken(e) !== undefined;
  // The status bar says how a compile ended, its install included, and a
  // dialog asks about a conflict.
  return !(
    finishOf(e) ||
    (kind.type === 'session' && kind.what.type === 'texInstalled') ||
    (kind.type === 'file' && kind.op.type === 'conflict')
  );
}

/** Whether two entries are about the same first file. */
const sameFile = ({ kind: a }: LogEntry, { kind: b }: LogEntry) =>
  a.type === 'file' && b.type === 'file' && a.rels[0] === b.rels[0];

/**
 * The notices on show once `e` is in the log. One that says the same gives way
 * to it, and so does a delete to another delete or its undo.
 */
export function addNotice(shown: readonly LogEntry[], e: LogEntry): LogEntry[] {
  const shows = isNotice(e);
  const undoes = e.kind.type === 'file' && e.kind.op.type === 'untrashed';
  const deletes = shows && trashToken(e) !== undefined;
  const over = (n: LogEntry) =>
    n.message === e.message ||
    (trashToken(n) !== undefined && (deletes || (undoes && sameFile(n, e))));
  const rest = shown.filter((n) => !over(n));
  return shows ? [...rest, e] : rest;
}
