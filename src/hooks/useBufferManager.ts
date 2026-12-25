// useBufferManager.ts — open text buffers and their close lifecycle.
//
// Persist-then-evict: closing a dirty buffer writes it first, and a file that
// fails to persist stays open and aborts a batch close. The buffers live in
// the workspace store; closing one is its `drop`. Quitting saves them all and
// closes none.

import { saveFailure } from '../lib/files';
import { changesEnded, saveOpen } from '../lib/saveOpen';
import { workspace } from '../lib/workspace';

/** Save `path` when it has unsaved edits; how the save failed, or null. */
async function persist(path: string): Promise<string | null> {
  if (!workspace.get().buffers.get(path)?.dirty) return null;
  try {
    await saveOpen(path);
    return null;
  } catch (e) {
    // Close never loses work: the file stays open and dirty.
    const failure = saveFailure(path, e);
    workspace.setStatus(failure);
    return failure;
  }
}

/** Save every file until none has unsaved text, and return why each that could not be saved could not. */
export async function saveAll(): Promise<string[]> {
  const failures = new Map<string, string>();
  for (;;) {
    const open = [...workspace.get().buffers];
    const next = open.find(([path, buf]) => buf.dirty && !failures.has(path));
    if (!next) {
      if (await changesEnded()) continue;
      return [...failures.values()];
    }
    const failure = await persist(next[0]);
    if (failure !== null) failures.set(next[0], failure);
  }
}

export function useBufferManager() {
  /** Close a file, or say and return why it could not be saved (it stays open). */
  async function handleCloseBuffer(path: string): Promise<string | null> {
    await changesEnded();
    // Again while text is typed, or a change begins, during the save.
    do {
      const failure = await persist(path);
      if (failure !== null) return failure;
    } while (workspace.get().buffers.get(path)?.dirty || (await changesEnded()));
    workspace.drop(path);
    return null;
  }

  /** Close the files `which` picks, up to the first that could not be saved, and return why it could not. */
  async function closeMany(which: (path: string) => boolean): Promise<string | null> {
    // A rename gives an open file another path.
    await changesEnded();
    for (const p of [...workspace.get().buffers.keys()].filter(which)) {
      const failure = await handleCloseBuffer(p);
      if (failure !== null) return failure;
    }
    return null;
  }

  return {
    handleCloseBuffer,
    handleCloseOthers: (keep: string) => closeMany((path) => path !== keep),
    handleCloseAll: () => closeMany(() => true),
  };
}
