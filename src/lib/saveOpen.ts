// saveOpen.ts — saving open documents, one file's reads and writes in turn.

import { changesDisk } from './buffers';
import { saveTex } from './files';
import { workspace } from './workspace';

/** What was last asked for of each file, while it runs or waits. */
const last = new Map<string, Promise<unknown>>();

/**
 * Run `work` on the file `path` once what was asked for before has ended,
 * however it ended. Saves take turns, and so does what reads the file to compare
 * it with an open document, or a save under way would look like a change from
 * outside. `work` must not wait for another turn on the same file.
 */
export function inTurn<T>(path: string, work: () => Promise<T>): Promise<T> {
  const before = last.get(path);
  const turn = (before ? before.then(work, work) : work()).finally(() => {
    if (last.get(path) === turn) last.delete(path);
  });
  last.set(path, turn);
  return turn;
}

/**
 * Save an open document: the text it holds when its turn comes. Returns whether
 * that differs from what was on disk.
 */
export function saveOpen(path: string): Promise<boolean> {
  return inTurn(path, async () => {
    const buf = workspace.get().buffers.get(path);
    // Closed or renamed while this waited.
    if (!buf) return false;
    await saveTex(path, buf.value, buf.disk);
    workspace.markSaved(path, buf.value);
    return changesDisk(buf, buf.value);
  });
}
