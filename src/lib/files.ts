import { baseName, dirName, safeName } from './paths';
import { fileIn, inFolder, partsOf, relOf, type ProjectFile } from './projectFile';
import { TEXT_EXTENSIONS } from './generated/structure';
import { errorText } from './errorText';
import { saveRefused, writesHeld } from './externalChange';
import { blob, request } from './service.tauri';

export type TreeEntry = {
  name: string;
  path: ProjectFile;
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
export async function loadPreviewBytes(file: ProjectFile): Promise<Uint8Array> {
  return await blob('fileReadBytes', partsOf(file));
}

/** Bytes above which the editor shows an honest placeholder instead of full text. */
export const LARGE_FILE_BYTES = 500_000;

/** Create an empty file in the folder `dir`, and return it. */
export async function createFile(dir: ProjectFile, name: string): Promise<ProjectFile> {
  const clean = safeName(name) || 'untitled.tex';
  const file = inFolder(dir, clean);
  await request('fileSave', { ...partsOf(file), text: '', base: null });
  return file;
}

/** Give a file another name in its folder, and return it under that name. */
export async function renamePath(file: ProjectFile, newName: string): Promise<ProjectFile> {
  const clean = safeName(newName);
  if (!clean) throw new Error('empty name');
  const { rootId, rel } = partsOf(file);
  const renamed = inFolder(fileIn(rootId, dirName(rel)), clean);
  await request('fileRename', { rootId, oldRel: rel, newRel: relOf(renamed) });
  return renamed;
}

/** One folder's entries as the service lists them. Throws when unreadable. */
export async function listDir1Level(dir: ProjectFile): Promise<TreeEntry[]> {
  const entries = await request('fileList', partsOf(dir));
  return entries.map(({ name, entryType }) => ({
    name,
    path: inFolder(dir, name),
    type: entryType === 'dir' ? 'dir' : 'file',
  }));
}

/** The files of `rels` (root-relative) whose own name contains `query`, in any letter case. */
export function matchNames(rels: readonly string[], query: string): string[] {
  // A disk may spell an accent in another form than the keyboard.
  const fold = (s: string) => s.normalize().toLowerCase();
  const q = fold(query.trim());
  return rels.filter((rel) => fold(baseName(rel)).includes(q));
}

/** Letter case aside, as the service lists a folder. */
function byName(a: TreeEntry, b: TreeEntry): number {
  const [x, y] = [a.name.toLowerCase(), b.name.toLowerCase()];
  if (x === y) return a.name < b.name ? -1 : 1;
  return x < y ? -1 : 1;
}

/**
 * The tree of the folder `dir` with only the files `rels` (relative to it) and the folders that hold
 * them, folders first.
 */
export function treeOf(dir: ProjectFile, rels: readonly string[]): TreeEntry[] {
  const files: TreeEntry[] = [];
  const folders = new Map<string, string[]>();
  for (const rel of rels) {
    const cut = rel.indexOf('/');
    if (cut < 0) {
      files.push({ name: rel, path: inFolder(dir, rel), type: 'file' });
      continue;
    }
    const name = rel.slice(0, cut);
    const inside = folders.get(name) ?? [];
    inside.push(rel.slice(cut + 1));
    folders.set(name, inside);
  }
  const dirs = [...folders].map(([name, inside]): TreeEntry => {
    const path = inFolder(dir, name);
    return { name, path, type: 'dir', children: treeOf(path, inside) };
  });
  return [...dirs.sort(byName), ...files.sort(byName)];
}

export async function loadTex(file: ProjectFile): Promise<string> {
  return await request('fileRead', partsOf(file));
}

/**
 * Run `send`, a request that saves the text of the buffer `path`. Refused while
 * a conflict of the file is open. When the request is refused, the file is
 * looked at again, so its conflict reaches the user.
 */
export async function sendText<T>(path: ProjectFile, send: () => Promise<T>): Promise<T> {
  if (writesHeld(path)) throw new Error('changed on disk: reload or keep your edits first');
  return send().catch((e: unknown) => {
    saveRefused(path);
    throw e;
  });
}

/**
 * Save a buffer through the service: conflict check + write +
 * history revision in one call. `expected` is what the buffer last synced
 * from disk; refused when the disk holds something else the caller has not
 * seen, and without it the save only creates a file.
 */
export async function saveTex(
  path: ProjectFile,
  content: string,
  expected?: string,
): Promise<void> {
  const params = { ...partsOf(path), text: content, base: expected ?? null };
  await sendText(path, () => request('fileSave', params));
}

/** The status line of a save that failed. */
export function saveFailure(path: ProjectFile, e: unknown): string {
  return `save failed: ${relOf(path)} (${errorText(e, 120)})`;
}
