// history.tauri.ts — desktop implementation of the history seam: the Rust
// store over the operation contract, with raw revision bytes as blobs.

import { blob, request } from './core-request.tauri';
import type { HistoryStore } from './history';

export const desktopHistory: HistoryStore = {
  list: (rootId, rel) => request('historyList', { rootId, rel }),
  restoreRevision: (rootId, rel, rev) => blob('historyRestore', { rootId, rel, rev }),
};
