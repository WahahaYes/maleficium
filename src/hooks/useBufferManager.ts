// useBufferManager.ts — open text buffers and their close lifecycle.
//
// Persist-then-evict: closing a dirty buffer writes it first, and a file that
// fails to persist stays open and aborts a batch close. The buffers live in
// the workspace store; closing one is its `drop`.

import type { BufferState } from '../lib/buffers';
import { saveFailure, saveTex } from '../lib/files';
import { workspace } from '../lib/workspace';

/** Save `path` when it has unsaved edits; false when the save failed. */
async function persist(path: string): Promise<boolean> {
  const cur: BufferState | undefined = workspace.get().buffers.get(path);
  if (!cur?.dirty) return true;
  try {
    await saveTex(path, cur.value, cur.disk);
    return true;
  } catch (e) {
    // Close never loses work: the file stays open and dirty.
    workspace.setStatus(saveFailure(path, e));
    return false;
  }
}

export function useBufferManager() {
  /** Close a file; false when it could not be saved (it stays open). */
  async function handleCloseBuffer(path: string): Promise<boolean> {
    if (!(await persist(path))) return false;
    workspace.drop(path);
    return true;
  }

  /** Close files up to the first that could not be saved; false when there is one. */
  async function closeMany(paths: string[]): Promise<boolean> {
    for (const p of paths) if (!(await handleCloseBuffer(p))) return false;
    return true;
  }

  return {
    handleCloseBuffer,
    handleCloseOthers: (keep: string) =>
      closeMany([...workspace.get().buffers.keys()].filter((k) => k !== keep)),
    handleCloseAll: () => closeMany([...workspace.get().buffers.keys()]),
  };
}
