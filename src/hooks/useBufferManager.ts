// useBufferManager.ts — open text buffers and their close lifecycle.
//
// Persist-then-evict: closing a dirty buffer writes it first, and a file that
// fails to persist stays open and aborts a batch close. The buffers live in
// the workspace store; closing one is its `drop`.

import type { BufferState } from '../lib/buffers';
import { emit, errorText } from '../lib/events';
import { saveTex } from '../lib/files';
import { hasDir } from '../lib/paths';
import { workspace } from '../lib/workspace';

/** Save `path` when it is the showing file and has unsaved edits; false when the save failed. */
async function persistActive(path: string): Promise<boolean> {
  const { active, buffers } = workspace.get();
  if (path !== active.path || !hasDir(path)) return true;
  const cur: BufferState | undefined = buffers.get(path);
  if (!cur?.dirty) return true;
  try {
    await saveTex(path, cur.value, cur.disk);
    return true;
  } catch (e) {
    // Close never loses work: the file stays open and dirty.
    emit({
      scope: 'fs',
      kind: 'error',
      actor: 'user',
      message: `save failed: ${path} (${errorText(e, 120)})`,
      event: { action: 'file.save-failed', path, trigger: 'close', error: errorText(e) },
    });
    return false;
  }
}

export function useBufferManager() {
  async function handleCloseBuffer(path: string) {
    if (!(await closeBufferQuiet(path))) return;
    emit({
      scope: 'fs',
      kind: 'info',
      actor: 'user',
      message: 'closed ' + path,
      event: { action: 'file.close', path },
    });
  }

  // Close without emitting (batch callers emit once for the batch).
  async function closeBufferQuiet(path: string): Promise<boolean> {
    if (!(await persistActive(path))) return false;
    workspace.drop(path);
    return true;
  }

  // Close-all / close-others (persist-then-evict per file; dirty-never-lost:
  // a file that fails to persist stays open and aborts the batch).
  async function handleCloseOthers(keep: string) {
    const paths = [...workspace.get().buffers.keys()].filter((k) => k !== keep);
    let n = 0;
    for (const p of paths) {
      if (await closeBufferQuiet(p)) n++;
      else break;
    }
    emit({
      scope: 'fs',
      kind: 'info',
      actor: 'user',
      message: `closed ${n} other file${n === 1 ? '' : 's'}`,
      event: { action: 'file.close-many', count: n, kept: workspace.get().active.path },
    });
  }

  /** Close every open file; false when one could not be saved (it stays open). */
  async function handleCloseAll(): Promise<boolean> {
    const paths = [...workspace.get().buffers.keys()];
    let n = 0;
    for (const p of paths) {
      if (await closeBufferQuiet(p)) n++;
      else break;
    }
    emit({
      scope: 'fs',
      kind: 'info',
      actor: 'user',
      message: `closed ${n} file${n === 1 ? '' : 's'}`,
      event: { action: 'file.close-many', count: n },
    });
    return n === paths.length;
  }

  return {
    handleCloseBuffer,
    handleCloseOthers,
    handleCloseAll,
  };
}
