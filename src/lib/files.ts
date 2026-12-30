// files.ts — the open project's files: the tree, which file shows, and what the
// user does to them.
//
// What is open and listed is in the workspace store, read again after every
// await. The service logs how each change ended, so a failure is not told here.
// It tells the window of every change but its own, after which the tree is
// listed again here.

import { errorText } from './errorText';
import { kindOf } from './fileKind';
import type { WatchEvent } from './generated/api';
import { safeName } from './paths';
import { fileIn, inFolder, partsOf, relOf, type ProjectFile } from './projectFile';
import { changeFiles, checkDisk, inTurn, onceSaved, saveOpen } from './saveOpen';
import { request } from './service.tauri';
import { tell } from './tell';
import { inOpenProject, openPaths, workspace } from './workspace';

/** A file of more bytes than this is named and not shown. */
const LARGE_FILE_BYTES = 500_000;

let listings = 0;

/**
 * List the project's folder, the open ones in it and the deleted files again. One
 * that cannot be read lists nothing, which is told of the project's own and of
 * `asked`.
 */
export async function refreshTree(asked?: ProjectFile): Promise<void> {
  const { project, tree } = workspace.get();
  if (!project) return;
  const { rootId } = project;
  const listing = ++listings;
  const root = fileIn(rootId, '');
  const list = async (dir: ProjectFile) => {
    const entries = await request('fileList', partsOf(dir)).catch((e: unknown) => {
      if (dir === root || dir === asked)
        tell(`Could not list ${relOf(dir) || project.root}: ${errorText(e)}`);
      return [];
    });
    return [dir, entries] as const;
  };
  const [deleted, ...listed] = await Promise.all([
    request('trashList', { rootId }).catch(() => []),
    ...[root, ...tree.open].map(list),
  ]);
  // Another one began since, or another project is open.
  if (listing === listings && inOpenProject(root))
    workspace.setTree({ listed: new Map(listed), deleted });
}

/** Open or close a folder of the tree. */
export function toggleFolder(dir: ProjectFile): void {
  const open = new Set(workspace.get().tree.open);
  if (!open.delete(dir)) open.add(dir);
  workspace.setTree({ open });
  void refreshTree(dir);
}

/** The session says that others changed files; with no `changes`, any may have changed. */
export function filesChanged(rootId: string | undefined, changes: WatchEvent[]): void {
  if (rootId !== workspace.get().project?.rootId) return;
  void refreshTree();
  // An open file is touched by a change to a folder it is in, and in any letter
  // case: another program may have changed only that.
  const folded = (rel: string) => `${rel.normalize().toLowerCase()}/`;
  const changed = changes.map((c) => folded(c.rel));
  const isTouched = (file: ProjectFile) =>
    changes.length === 0 || changed.some((c) => folded(relOf(file)).startsWith(c));
  void checkDisk(openPaths(workspace.get()).filter(isTouched));
}

let clicks = 0;

/** Show `file`, once the one that is left is saved. The latest call wins. */
export async function openFile(file: ProjectFile): Promise<void> {
  if (!inOpenProject(file)) return;
  const click = ++clicks;
  const isStale = () => click !== clicks || !inOpenProject(file);
  const { active, buffers } = workspace.get();
  // One that cannot be saved stays unsaved, and the log says why.
  if (active && active.path !== file && buffers.get(active.path)?.dirty)
    await saveOpen(active.path).catch(() => {});
  if (isStale()) return;
  if (kindOf(file) !== 'text') return workspace.activate(file, 'preview');
  if (workspace.get().buffers.has(file)) return workspace.activate(file);
  try {
    const read = await request('fileRead', { ...partsOf(file), max: LARGE_FILE_BYTES });
    if (isStale()) return;
    if (!read) throw new Error('it is not there any more');
    if (read.text === null) workspace.activate(file, 'large');
    else workspace.openBuffer(file, read.text);
  } catch (e) {
    if (!isStale()) tell(`Could not open ${relOf(file)}: ${errorText(e)}`);
  }
}

/** Make an empty file in the folder `dir`, and show it. */
export async function createFile(dir: ProjectFile, name: string): Promise<void> {
  const file = inFolder(dir, safeName(name));
  try {
    await request('fileSave', { ...partsOf(file), text: '', base: null });
  } catch {
    return;
  }
  if (relOf(dir)) workspace.setTree({ open: new Set(workspace.get().tree.open).add(dir) });
  await refreshTree();
  await openFile(file);
}

/** Give `file` another name in its folder. */
export async function renameFile(file: ProjectFile, name: string): Promise<void> {
  const { rootId, rel } = partsOf(file);
  const newRel = rel.replace(/[^/]*$/, () => safeName(name));
  const to = fileIn(rootId, newRel);
  const rename = async () => {
    // One document would take the other's place, whose text may be nowhere else.
    const { buffers } = workspace.get();
    if (to !== file && buffers.has(file) && buffers.has(to))
      return tell(`${newRel} is open in another tab: choose another name`);
    await request('fileRename', { rootId, oldRel: rel, newRel });
    workspace.rename(file, to);
  };
  // A save that landed after it would write the old file afresh.
  await changeFiles(() => inTurn(file, rename)).catch(() => {});
  await refreshTree();
}

/** Move `file` to the trash, with the text it has now. */
export async function deleteFile(file: ProjectFile): Promise<void> {
  const { rootId, rel } = partsOf(file);
  const remove = async () => {
    await request('fileTrash', { rootId, rel, confirm: rel });
    // What was typed meanwhile is in no other place.
    if (!workspace.get().buffers.get(file)?.dirty) workspace.drop(file);
  };
  await changeFiles(() => onceSaved(file, remove)).catch(() => {});
  await refreshTree();
}

/** Bring back the deleted file that `token` names, else the one deleted last. */
export async function undoDelete(token?: string): Promise<void> {
  const { rootId } = workspace.get().project ?? {};
  if (!rootId) return;
  const root = fileIn(rootId, '');
  // One at a time: a second undo takes the file deleted before the first one's.
  await inTurn(root, async () => {
    const last = token ?? workspace.get().tree.deleted[0]?.token;
    if (!last || !inOpenProject(root)) return;
    const back = await request('fileUndoTrash', { rootId, token: last }).catch(() => null);
    // It may still be open, with another text.
    if (back !== null) await checkDisk([fileIn(rootId, back)]);
    await refreshTree();
  });
}
