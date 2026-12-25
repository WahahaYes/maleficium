// saveOpen.ts — saving open documents, one save of a file at a time.

import { changesDisk } from './buffers';
import { saveTex } from './files';
import { workspace } from './workspace';

/** The last save asked for of each file, while it runs or waits. */
const saves = new Map<string, Promise<boolean>>();

/**
 * Save an open document, once an earlier save of it has ended: two at once
 * would each take the other's text for a change from outside. Saves the text it
 * holds by then, and returns whether that differs from what was on disk.
 */
export function saveOpen(path: string): Promise<boolean> {
  const write = async () => {
    const buf = workspace.get().buffers.get(path);
    // Closed or renamed while this waited.
    if (!buf) return false;
    await saveTex(path, buf.value, buf.disk);
    workspace.markSaved(path, buf.value);
    return changesDisk(buf, buf.value);
  };
  const before = saves.get(path);
  const save = (before ? before.then(write, write) : write()).finally(() => {
    if (saves.get(path) === save) saves.delete(path);
  });
  saves.set(path, save);
  return save;
}
