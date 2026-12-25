// useBufferManager.ts — open text buffers and their close lifecycle.
//
// Persist-then-evict: closing a dirty buffer writes it first, and a file that
// fails to persist stays open and aborts a batch close. The buffers live in
// the workspace store; closing one is its `drop`. Quitting saves them all and
// closes none.

import type { BufferState } from '../lib/buffers';
import { saveFailure, saveTex } from '../lib/files';
import { workspace } from '../lib/workspace';

/** Save `path` when it has unsaved edits; how the save failed, or null. */
async function persist(path: string): Promise<string | null> {
  const cur: BufferState | undefined = workspace.get().buffers.get(path);
  if (!cur?.dirty) return null;
  try {
    await saveTex(path, cur.value, cur.disk);
  } catch (e) {
    // Close never loses work: the file stays open and dirty.
    const failure = saveFailure(path, e);
    workspace.setStatus(failure);
    return failure;
  }
  // Text typed during the save is still unsaved.
  if (workspace.get().buffers.get(path)?.value === cur.value) workspace.markSaved(path);
  else workspace.acknowledgeDisk(path, cur.value);
  return null;
}

/** Save every file until none has unsaved text, and return why each that could not be saved could not. */
export async function saveAll(): Promise<string[]> {
  const failures = new Map<string, string>();
  for (;;) {
    const open = [...workspace.get().buffers];
    const next = open.find(([path, buf]) => buf.dirty && !failures.has(path));
    if (!next) return [...failures.values()];
    const failure = await persist(next[0]);
    if (failure !== null) failures.set(next[0], failure);
  }
}

export function useBufferManager() {
  /** Close a file, or say and return why it could not be saved (it stays open). */
  async function handleCloseBuffer(path: string): Promise<string | null> {
    const failure = await persist(path);
    if (failure === null) workspace.drop(path);
    return failure;
  }

  /** Close files up to the first that could not be saved, and return why it could not. */
  async function closeMany(paths: string[]): Promise<string | null> {
    for (const p of paths) {
      const failure = await handleCloseBuffer(p);
      if (failure !== null) return failure;
    }
    return null;
  }

  return {
    handleCloseBuffer,
    handleCloseOthers: (keep: string) =>
      closeMany([...workspace.get().buffers.keys()].filter((k) => k !== keep)),
    handleCloseAll: () => closeMany([...workspace.get().buffers.keys()]),
  };
}
