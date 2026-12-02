import { dialog, fs, lookupProjectRoot } from './fs-provider';
import { baseName, dirName, joinPath, safeName } from './paths';
import { TEXT_EXTENSIONS } from './generated/structure';
import { writesHeld } from './externalChange';
import { request } from './core-request.tauri';
import type { RecordOutcome } from './history';

export type TreeEntry = {
  name: string;
  path: string;
  type: 'dir' | 'file';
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

/** Files/dirs never shown when `filterHidden` is on (build artifacts + trash). */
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
  // Preset hook: `?project=/abs/dir` (or `#project=…`) preselects the root
  // without a dialog. No param → dialog.
  try {
    const q = new URLSearchParams(window.location.search);
    const h = window.location.hash.match(/project=([^&]+)/);
    const preset = q.get('project') ?? (h ? decodeURIComponent(h[1]) : null);
    if (preset) return preset;
  } catch {
    /* fall through to dialog */
  }
  const path = await dialog().openDirectory({ recursive: true });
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

/**
 * Full recursive walk for background scans — never on the open path. An
 * unreadable root throws; an unreadable subdirectory lists as empty so one
 * bad folder does not hide the rest of the tree.
 */
export async function listTreeDeep(root: string): Promise<TreeEntry[]> {
  const entries = await fs().listDir(root);
  const result: TreeEntry[] = [];
  const dirs: TreeEntry[] = [];
  for (const entry of entries) {
    if (isHiddenName(entry.name)) continue;
    const isDir = 'children' in entry ? !!entry.children : entry.isDirectory;
    const fullPath = joinPath(root, entry.name);
    const child: TreeEntry = { name: entry.name, path: fullPath, type: isDir ? 'dir' : 'file' };
    if (isDir) {
      child.children = await listTreeDeep(fullPath).catch(() => []);
      dirs.push(child);
    } else {
      result.push(child);
    }
  }
  return [...sortTreeEntries(dirs), ...sortTreeEntries(result)];
}

/** Single-level listing for lazy tree expansion (metadata only, sorted). Throws when unreadable. */
export async function listDir1Level(dir: string): Promise<TreeEntry[]> {
  const entries = await fs().listDir(dir);
  const out: TreeEntry[] = [];
  for (const entry of entries) {
    if (isHiddenName(entry.name)) continue;
    const isDir = 'children' in entry ? !!entry.children : entry.isDirectory;
    const fullPath = joinPath(dir, entry.name);
    out.push({ name: entry.name, path: fullPath, type: isDir ? 'dir' : 'file' });
  }
  return sortTreeEntries(out);
}

export async function loadTex(path: string): Promise<string> {
  return await fs().readText(path);
}

/**
 * Save a buffer through the core file service: conflict check + write +
 * history revision in one call. `expected` is what the buffer last synced
 * from disk; refused when the disk holds something else the caller has not
 * seen. Returns the revision outcome for the caller's event log. Paths
 * outside any open project are refused: dialog destinations go through
 * `saveTexToDisk` instead.
 */
export async function saveTex(
  path: string,
  content: string,
  expected?: string,
): Promise<RecordOutcome> {
  if (writesHeld(path)) throw new Error('changed on disk: reload or keep your edits first');
  const proj = lookupProjectRoot(path);
  if (!proj) throw new Error('outside any open project: ' + path);
  return request('fileSave', {
    rootId: proj.rootId,
    rel: proj.rel,
    text: content,
    base: expected ?? null,
  });
}

/** False when the user cancelled the dialog; a browser download counts as saved. */
export async function saveTexToDisk(name: string, content: string): Promise<boolean> {
  let path: string | null;
  try {
    path = await dialog().saveFile({
      defaultPath: name,
      filters: [{ name: 'LaTeX', extensions: ['tex'] }],
    });
  } catch {
    // No native save dialog (plain browser): hand the text over as a download.
    const blob = new Blob([content], { type: 'text/plain' });
    const url = URL.createObjectURL(blob);
    const anchor = document.createElement('a');
    anchor.href = url;
    anchor.download = name;
    anchor.click();
    URL.revokeObjectURL(url);
    return true;
  }
  if (!path) return false;
  await fs().writeText(path, content);
  return true;
}
