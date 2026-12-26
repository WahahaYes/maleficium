import { dialog, fs, projectPath } from './fs-provider';
import { baseName, dirName, joinPath, safeName } from './paths';
import { TEXT_EXTENSIONS } from './generated/structure';
import { errorText } from './errorText';
import { saveRefused, writesHeld } from './externalChange';
import { request } from './service.tauri';

export type TreeEntry = {
  name: string;
  path: string;
  type: 'dir' | 'file';
  /** What a folder of a filtered tree shows; another folder is listed when it opens. */
  children?: TreeEntry[];
};

/** Lowercased extensions that get a rich preview instead of the text editor. */
const IMAGE_EXT = new Set(['.png', '.jpg', '.jpeg', '.gif', '.bmp', '.webp', '.svg']);
const VIDEO_EXT = new Set(['.mp4', '.webm', '.ogv', '.mov', '.mkv']);
const PDF_EXT = new Set(['.pdf']);

export type PreviewKind = 'text' | 'image' | 'video' | 'pdf' | 'binary';

/** Extensions that open as editable text (everything else previews). */
const TEXT_EXT = new Set(TEXT_EXTENSIONS);

/** Lowercased extension including the dot, or '' when there is none. */
export function extOf(path: string): string {
  const name = baseName(path);
  const dot = name.lastIndexOf('.');
  return dot >= 0 ? name.slice(dot).toLowerCase() : '';
}

/** MIME type for object-URL previews. Single ext→mime table. */
const MIME_FOR_EXT: Record<string, string> = {
  '.png': 'image/png',
  '.jpg': 'image/jpeg',
  '.jpeg': 'image/jpeg',
  '.gif': 'image/gif',
  '.bmp': 'image/bmp',
  '.webp': 'image/webp',
  '.svg': 'image/svg+xml',
  '.mp4': 'video/mp4',
  '.webm': 'video/webm',
  '.ogv': 'video/ogg',
  '.ogg': 'video/ogg',
  '.mov': 'video/quicktime',
  '.mkv': 'video/x-matroska',
};

/** MIME type for a path; unknown → application/octet-stream. */
export function mimeFor(path: string): string {
  return MIME_FOR_EXT[extOf(path)] ?? 'application/octet-stream';
}

/** Classify a path for the editor-vs-preview decision (extension only, cheap). */
export function previewKindFor(path: string): PreviewKind {
  const ext = extOf(path);
  if (IMAGE_EXT.has(ext)) return 'image';
  if (VIDEO_EXT.has(ext)) return 'video';
  if (PDF_EXT.has(ext)) return 'pdf';
  if (!ext || TEXT_EXT.has(ext)) return 'text';
  return 'binary';
}

/** True when the path should open in a preview surface, not the text editor. */
export function isPreviewable(path: string): boolean {
  return previewKindFor(path) !== 'text';
}

/** Read a file as bytes for object-URL previews (images/video/pdf). */
export async function loadPreviewBytes(path: string): Promise<Uint8Array> {
  return await fs().readBytes(path);
}

/** Files/dirs never shown in the tree (build artifacts + trash). */
const HIDDEN_EXACT = new Set(['.git', '.maleficium-trash', 'out']);
const HIDDEN_SUFFIX = ['.aux', '.log', '.fls', '.fdb_latexmk', '.synctex.gz'];

/** Bytes above which the editor shows an honest placeholder instead of full text. */
export const LARGE_FILE_BYTES = 500_000;

export function isHiddenName(name: string): boolean {
  if (HIDDEN_EXACT.has(name)) return true;
  if (name.startsWith('.') && name !== '.maleficium.json' && name !== '.gitignore') return true;
  return HIDDEN_SUFFIX.some((s) => name.endsWith(s));
}

/** Sort dirs-first, case-insensitive (deterministic: tie-break by raw name). */
export function sortTreeEntries<T extends { name: string; type: string }>(entries: T[]): T[] {
  return [...entries].sort((a, b) => {
    const aDir = a.type === 'dir' ? 0 : 1;
    const bDir = b.type === 'dir' ? 0 : 1;
    if (aDir !== bDir) return aDir - bDir;
    const c = a.name.toLowerCase().localeCompare(b.name.toLowerCase());
    return c !== 0 ? c : a.name < b.name ? -1 : a.name > b.name ? 1 : 0;
  });
}

export async function openProject(): Promise<string | null> {
  const path = await dialog().openDirectory();
  return path ?? null;
}

/** Create an empty file (parents must exist); returns the absolute path. */
export async function createFile(dir: string, name: string): Promise<string> {
  const clean = safeName(name) || 'untitled.tex';
  const full = joinPath(dir, clean);
  await fs().writeBytes(full, new Uint8Array());
  return full;
}

/** Rename within the same tree; returns the new absolute path. */
export async function renamePath(oldPath: string, newName: string): Promise<string> {
  const clean = safeName(newName);
  if (!clean) throw new Error('empty name');
  const full = joinPath(dirName(oldPath), clean);
  await fs().rename(oldPath, full);
  return full;
}

/** Single-level listing for lazy tree expansion (metadata only, sorted). Throws when unreadable. */
export async function listDir1Level(dir: string): Promise<TreeEntry[]> {
  const entries = await fs().listDir(dir);
  const out: TreeEntry[] = [];
  for (const entry of entries) {
    if (isHiddenName(entry.name)) continue;
    const fullPath = joinPath(dir, entry.name);
    out.push({ name: entry.name, path: fullPath, type: entry.isDirectory ? 'dir' : 'file' });
  }
  return sortTreeEntries(out);
}

/** The files of `rels` (root-relative) whose own name contains `query`, in any letter case. */
export function matchNames(rels: readonly string[], query: string): string[] {
  // A disk may spell an accent in another form than the keyboard.
  const fold = (s: string) => s.normalize().toLowerCase();
  const q = fold(query.trim());
  return rels.filter((rel) => fold(baseName(rel)).includes(q));
}

/** The tree of the folder `dir` with only the files `rels` (relative to it) and the folders that hold them. */
export function treeOf(dir: string, rels: readonly string[]): TreeEntry[] {
  const entries: TreeEntry[] = [];
  const folders = new Map<string, string[]>();
  for (const rel of rels) {
    const cut = rel.indexOf('/');
    if (cut < 0) {
      entries.push({ name: rel, path: joinPath(dir, rel), type: 'file' });
      continue;
    }
    const name = rel.slice(0, cut);
    const inside = folders.get(name) ?? [];
    inside.push(rel.slice(cut + 1));
    folders.set(name, inside);
  }
  for (const [name, inside] of folders) {
    const path = joinPath(dir, name);
    entries.push({ name, path, type: 'dir', children: treeOf(path, inside) });
  }
  return sortTreeEntries(entries);
}

export async function loadTex(path: string): Promise<string> {
  return await fs().readText(path);
}

/**
 * Save a buffer through the service: conflict check + write +
 * history revision in one call. `expected` is what the buffer last synced
 * from disk; refused when the disk holds something else the caller has not
 * seen, and without it the save only creates a file. A refused file is looked
 * at again, so its conflict reaches the user. Paths outside any open project
 * are refused.
 */
export async function saveTex(path: string, content: string, expected?: string): Promise<void> {
  if (writesHeld(path)) throw new Error('changed on disk: reload or keep your edits first');
  await request('fileSave', {
    ...projectPath(path),
    text: content,
    base: expected ?? null,
  }).catch((e: unknown) => {
    saveRefused(path);
    throw e;
  });
}

/** The status line of a save that failed. */
export function saveFailure(path: string, e: unknown): string {
  return `save failed: ${path} (${errorText(e, 120)})`;
}
