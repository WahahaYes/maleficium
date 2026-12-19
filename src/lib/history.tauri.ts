// history.tauri.ts — desktop implementation of the history seam: the Rust
// store over the operation contract, with raw revision bytes as blobs.

import { blob, request } from './core-request.tauri';
import type { HistoryStore } from './history';

async function bytesOrNull(p: Promise<Uint8Array>): Promise<Uint8Array | null> {
  try {
    return await p;
  } catch {
    return null;
  }
}

export const desktopHistory: HistoryStore = {
  listRevisions: (rootId, rel) => request('historyList', { rootId, rel }),
  getRevision: (rootId, rel, rev) => bytesOrNull(blob('historyGet', { rootId, rel, rev })),
  restoreRevision: (rootId, rel, rev) => bytesOrNull(blob('historyRestore', { rootId, rel, rev })),
  retentionInfo: (rootId) => request('historyRetention', { rootId }),
  batchFiles: (rootId, batch) => request('historyBatchFiles', { rootId, batch }),
};
