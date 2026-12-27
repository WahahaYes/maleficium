// externalChange.ts — what an open buffer does when its file changes on disk.
//
// Content decides, not the watch event kind: an in-place write and a
// rename-over save look different to the watcher but leave the same bytes.
// Paths with an unresolved conflict are held here so no save path can write
// over the disk change before the user chooses.

import type { BufferState } from './buffers';
import { folded } from './paths';
import { partsOf, type ProjectFile } from './projectFile';
import { request } from './service.tauri';

/**
 * - `none`: the disk still holds what the buffer last synced.
 * - `sync`: the disk now matches the buffer's text; mark it clean.
 * - `reload`: no unsaved edits; take the disk content.
 * - `conflict`: unsaved edits and a different disk; the user chooses.
 */
export type ExternalAction = 'none' | 'sync' | 'reload' | 'conflict';

export function decideExternal(
  buf: Pick<BufferState, 'value' | 'dirty' | 'disk'>,
  onDisk: string,
): ExternalAction {
  if (onDisk === buf.disk) return 'none';
  if (onDisk === buf.value) return 'sync';
  if (!buf.dirty) return 'reload';
  return 'conflict';
}

/**
 * The paths of `open` that `changed` names, or that lie in a folder it names, in
 * any letter case: a rename outside the app may have changed only that. One
 * too many is only looked at.
 */
export function touched(
  open: Iterable<ProjectFile>,
  changed: readonly ProjectFile[],
): ProjectFile[] {
  // With a separator at its end, a path lies under itself too.
  const names = changed.map((c) => folded(`${c}/`));
  return [...open].filter((p) => names.some((c) => folded(`${p}/`).startsWith(c)));
}

const held = new Set<ProjectFile>();

/** Hold or release writes to `path` while its conflict is open. */
export function holdWrites(path: ProjectFile, on: boolean): void {
  if (on) held.add(path);
  else held.delete(path);
}

export function writesHeld(path: ProjectFile): boolean {
  return held.has(path);
}

let look: (path: ProjectFile) => void = () => {};

/** Have `cb` look at each file whose save is refused; returns the end of that. */
export function onSaveRefused(cb: (path: ProjectFile) => void): () => void {
  look = cb;
  return () => {
    look = () => {};
  };
}

export function saveRefused(path: ProjectFile): void {
  look(path);
}

/** The files of `paths` whose stat differs from the one in `stamps`, which takes the new ones. */
export async function restamped(
  paths: readonly ProjectFile[],
  stamps: Map<ProjectFile, string>,
): Promise<ProjectFile[]> {
  const changed: ProjectFile[] = [];
  for (const path of paths) {
    // A file that cannot be read now is looked at again on the next call.
    const stat = await request('fileStat', partsOf(path)).catch(() => undefined);
    if (stat === undefined) continue;
    const stamp = stat ? `${stat.mtimeMs}:${stat.size}` : 'gone';
    if (stamps.get(path) === stamp) continue;
    stamps.set(path, stamp);
    changed.push(path);
  }
  return changed;
}
