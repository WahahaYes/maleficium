// externalChange.ts — what an open buffer does when its file changes on disk.
//
// Content decides, not the watch event kind: an in-place write and a
// rename-over save look different to the watcher but leave the same bytes.
// Paths with an unresolved conflict are held here so no save path can write
// over the disk change before the user chooses.

import type { BufferState } from './buffers';
import { lookupProjectRoot } from './fs-provider';
import { relUnder } from './paths';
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

/** The paths of `open` that `changed` names, or that lie in a folder it names. */
export function touched(open: Iterable<string>, changed: readonly string[]): string[] {
  // With a separator at its end, a path lies under itself too.
  return [...open].filter((p) => changed.some((c) => relUnder(c, p + '/') !== null));
}

const held = new Set<string>();

/** Hold or release writes to `path` while its conflict is open. */
export function holdWrites(path: string, on: boolean): void {
  if (on) held.add(path);
  else held.delete(path);
}

export function writesHeld(path: string): boolean {
  return held.has(path);
}

let look: (path: string) => void = () => {};

/** Have `cb` look at each file whose save is refused; returns the end of that. */
export function onSaveRefused(cb: (path: string) => void): () => void {
  look = cb;
  return () => {
    look = () => {};
  };
}

export function saveRefused(path: string): void {
  look(path);
}

/** The project files of `paths` whose stat differs from the one in `stamps`, which takes the new ones. */
export async function restamped(
  paths: readonly string[],
  stamps: Map<string, string>,
): Promise<string[]> {
  const changed: string[] = [];
  for (const path of paths) {
    const at = lookupProjectRoot(path);
    // A file that cannot be read now is looked at again on the next call.
    const stat = at && (await request('fileStat', at).catch(() => undefined));
    if (!at || stat === undefined) continue;
    const stamp = stat ? `${stat.mtimeMs}:${stat.size}` : 'gone';
    if (stamps.get(path) === stamp) continue;
    stamps.set(path, stamp);
    changed.push(path);
  }
  return changed;
}
