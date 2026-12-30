// buffers.ts — multi-file edit buffers with per-file dirty tracking.
//
// Switching files preserves unsaved buffers (dirty dot, no prompt).
// Binary/large files never enter the map.

import type { ProjectFile } from './projectFile';

export interface BufferState {
  value: string;
  dirty: boolean;
  /** The file's content as last read or written by the app. */
  disk: string;
  /** Monotonic version for memo identity per buffer. */
  version: number;
  /** The disk holds another text than `disk`, which the user must decide on: no save until then. */
  conflict?: boolean;
}

/**
 * Record an edit. A value equal to what the buffer already holds is an echo,
 * not an edit: the map is returned untouched so nothing is marked dirty.
 */
export function updateBuffer(
  buffers: Map<ProjectFile, BufferState>,
  path: ProjectFile,
  value: string,
): Map<ProjectFile, BufferState> {
  const prev = buffers.get(path);
  if (prev && prev.value === value) return buffers;
  const next = new Map(buffers);
  next.set(path, { disk: '', ...prev, value, dirty: true, version: (prev?.version ?? 0) + 1 });
  return next;
}

/** Whether saving `text` writes something other than what is on disk. A
 *  buffer the app never loaded counts as changed. */
export function changesDisk(buf: BufferState | undefined, text: string): boolean {
  return buf == null || text !== buf.disk;
}

/** Record a save of `text`. Text typed since the save began stays unsaved. */
export function markSaved(
  buffers: Map<ProjectFile, BufferState>,
  path: ProjectFile,
  text: string,
): Map<ProjectFile, BufferState> {
  const prev = buffers.get(path);
  const dirty = prev?.value !== text;
  if (!prev || (prev.dirty === dirty && prev.disk === text)) return buffers;
  const next = new Map(buffers);
  next.set(path, { ...prev, dirty, disk: text });
  return next;
}

const MAX_BUFFERS = 10;

export function enforceBufferCap(
  buffers: Map<ProjectFile, BufferState>,
  active: ProjectFile,
): Map<ProjectFile, BufferState> {
  if (buffers.size <= MAX_BUFFERS) return buffers;
  const next = new Map(buffers);
  for (const k of [...next.keys()]) {
    if (next.size <= MAX_BUFFERS) break;
    if (k === active) continue;
    const b = next.get(k);
    if (b && !b.dirty) next.delete(k);
  }
  return next;
}

/** Re-key a buffer after a rename; untouched when the old path has none. */
export function renameBuffer(
  buffers: Map<ProjectFile, BufferState>,
  from: ProjectFile,
  to: ProjectFile,
): Map<ProjectFile, BufferState> {
  const prev = buffers.get(from);
  if (!prev) return buffers;
  const next = new Map(buffers);
  next.delete(from);
  next.set(to, prev);
  return next;
}

export function dropBuffer(
  buffers: Map<ProjectFile, BufferState>,
  path: ProjectFile,
): Map<ProjectFile, BufferState> {
  if (!buffers.has(path)) return buffers;
  const next = new Map(buffers);
  next.delete(path);
  return next;
}

/** Replace a buffer with disk content: clean, version bumped. */
export function reloadBuffer(
  buffers: Map<ProjectFile, BufferState>,
  path: ProjectFile,
  content: string,
): Map<ProjectFile, BufferState> {
  const next = new Map(buffers);
  next.set(path, {
    value: content,
    dirty: false,
    disk: content,
    version: (buffers.get(path)?.version ?? 0) + 1,
  });
  return next;
}

/** Record `content` as what the disk holds, keeping the buffer's text: any conflict is decided. */
export function acknowledgeDisk(
  buffers: Map<ProjectFile, BufferState>,
  path: ProjectFile,
  content: string,
): Map<ProjectFile, BufferState> {
  const prev = buffers.get(path);
  if (!prev || (prev.disk === content && !prev.conflict)) return buffers;
  const next = new Map(buffers);
  next.set(path, { ...prev, dirty: prev.value !== content, disk: content, conflict: false });
  return next;
}

/**
 * Take what the disk holds now: a buffer without unsaved text shows it, and one
 * with unsaved text that differs has a conflict.
 */
export function sawDisk(
  buffers: Map<ProjectFile, BufferState>,
  path: ProjectFile,
  content: string,
): Map<ProjectFile, BufferState> {
  const prev = buffers.get(path);
  if (!prev || content === prev.disk || content === prev.value)
    return acknowledgeDisk(buffers, path, content);
  if (!prev.dirty) return reloadBuffer(buffers, path, content);
  return new Map(buffers).set(path, { ...prev, conflict: true });
}
