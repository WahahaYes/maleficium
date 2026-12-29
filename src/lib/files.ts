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
};

/** The pictures a preview shows, by lowercased extension. */
const IMAGE_MIME: Record<string, string> = {
  '.png': 'image/png',
  '.jpg': 'image/jpeg',
  '.jpeg': 'image/jpeg',
  '.gif': 'image/gif',
  '.bmp': 'image/bmp',
  '.webp': 'image/webp',
  '.svg': 'image/svg+xml',
};

type PreviewKind = 'text' | 'image' | 'pdf' | 'binary';

/** Extensions that open as editable text (everything else previews). */
const TEXT_EXT = new Set(TEXT_EXTENSIONS);

/** Lowercased extension including the dot, or '' when there is none. */
export function extOf(path: string): string {
  const name = baseName(path);
  const dot = name.lastIndexOf('.');
  return dot >= 0 ? name.slice(dot).toLowerCase() : '';
}

/** The MIME type of the picture at `path`. */
export function imageMime(path: string): string {
  return IMAGE_MIME[extOf(path)];
}

/** Classify a path for the editor-vs-preview decision (extension only, cheap). */
export function previewKindFor(path: string): PreviewKind {
  const ext = extOf(path);
  if (ext in IMAGE_MIME) return 'image';
  if (ext === '.pdf') return 'pdf';
  if (!ext || TEXT_EXT.has(ext)) return 'text';
  return 'binary';
}

/** True when the path should open in a preview surface, not the text editor. */
export function isPreviewable(path: string): boolean {
  return previewKindFor(path) !== 'text';
}

/** Read a picture or a PDF as bytes, for its preview. */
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

/** A file under another name in its folder. */
export function renamed(file: ProjectFile, newName: string): ProjectFile {
  const clean = safeName(newName);
  if (!clean) throw new Error('empty name');
  const { rootId, rel } = partsOf(file);
  return inFolder(fileIn(rootId, dirName(rel)), clean);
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
 * seen.
 */
export async function saveTex(path: ProjectFile, content: string, expected: string): Promise<void> {
  const params = { ...partsOf(path), text: content, base: expected };
  await sendText(path, () => request('fileSave', params));
}

/** Why a file still has unsaved text, for the question whether to close. */
export function saveFailure(path: ProjectFile, e: unknown): string {
  return `save failed: ${relOf(path)} (${errorText(e, 120)})`;
}
