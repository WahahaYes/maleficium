// history.ts — the revision-history seam: app-local snapshots of project files.
//
// Revisions are keyed by (projectId, relPath) and addressed by opaque ids.
// The store is the Rust core (shared with the MCP server); the desktop impl
// reaches it over IPC. The project dir never holds history.

import type { FileRevisions } from './generated/api';
import type { RecordOutcome, RetentionInfo, Revision } from './generated/events';

export type { RecordOutcome, RetentionInfo, Revision };

export interface HistoryStore {
  /** A file's revisions, newest first (none when history is unreadable), and
   *  what the project's history keeps. */
  list(projectId: string, relPath: string): Promise<FileRevisions>;
  /** Write the revision back to disk (the replaced state is kept first).
   *  Rejects with the store's reason when it refuses. */
  restoreRevision(projectId: string, relPath: string, rev: string): Promise<Uint8Array>;
}

let impl: HistoryStore | null = null;

/** Register the platform implementation. Called once at boot. */
export function setHistoryStore(next: HistoryStore) {
  impl = next;
}

export function historyStore(): HistoryStore {
  if (!impl) throw new Error('history store not configured');
  return impl;
}
