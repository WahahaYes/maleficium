// useFileOps.ts — create, rename, reload, delete, clean, and undo-delete.
//
// Deletes go to the app-local trash and stay undoable; nothing is removed
// in place. The service marks every mutation as an own write, so the project
// watcher never echoes one back as an external change. It also logs how each
// ended, so a failure is not told here.

import { createFile, renamed } from '../lib/files';
import { outputsClean } from '../lib/compile';
import { fileIn, partsOf, relOf, type ProjectFile } from '../lib/projectFile';
import { changeFiles, inTurn, onceSaved } from '../lib/saveOpen';
import { request } from '../lib/service.tauri';
import { tell } from '../lib/tell';
import { workspace } from '../lib/workspace';

interface UseFileOpsDeps {
  mainFile: ProjectFile | null;
  reloadTree: () => Promise<unknown>;
  handleSelect: (path: ProjectFile) => Promise<void>;
  /** Has the open documents among `paths` take what the disk holds. */
  checkExternal: (paths: readonly ProjectFile[]) => Promise<void>;
}

export function useFileOps(deps: UseFileOpsDeps) {
  const { mainFile, reloadTree, handleSelect, checkExternal } = deps;

  async function handleCreate(dirPath: ProjectFile, name: string) {
    try {
      const full = await createFile(dirPath, name);
      await reloadTree();
      await handleSelect(full);
    } catch {
      // Logged.
    }
  }

  async function handleRename(oldPath: ProjectFile, newName: string) {
    try {
      const to = renamed(oldPath, newName);
      const rename = async () => {
        // One document would take the other's place, whose text may be nowhere else.
        const { buffers } = workspace.get();
        if (to !== oldPath && buffers.has(oldPath) && buffers.has(to))
          return tell(`${relOf(to)} is open in another tab: choose another name`);
        const { rootId, rel } = partsOf(oldPath);
        await request('fileRename', { rootId, oldRel: rel, newRel: relOf(to) });
        workspace.rename(oldPath, to);
      };
      // A save that landed after it would write the old file afresh.
      await changeFiles(() => inTurn(oldPath, rename));
      await reloadTree();
    } catch {
      // Logged.
    }
  }

  async function handleDelete(path: ProjectFile) {
    const { rootId, rel } = partsOf(path);
    const remove = async () => {
      await request('fileTrash', { rootId, rel, confirm: rel });
      workspace.drop(path);
    };
    try {
      // Undo Delete puts back what the disk holds.
      await changeFiles(() => onceSaved(path, remove));
    } catch {
      return;
    }
    await reloadTree();
  }

  async function handleClean() {
    if (!mainFile) return;
    // The backend owns the outdir: Clean names the main file, never a path.
    await outputsClean(mainFile).catch(() => {});
    await reloadTree();
  }

  /** Restore the deleted file that `token` names, else the one deleted last. */
  async function handleUndo(token?: string) {
    const { project } = workspace.get();
    if (!project) return;
    const { rootId } = project;
    // A call that names a closed project opens it again.
    const isOpen = () => workspace.get().project?.rootId === rootId;
    const restore = async () => {
      if (!isOpen()) return;
      const trashed = token ?? (await request('trashList', { rootId }))[0]?.token;
      if (!isOpen() || !trashed) return;
      const rel = await request('fileUndoTrash', { rootId, token: trashed });
      // It may still be open, with another text.
      await checkExternal([fileIn(rootId, rel)]);
    };
    // One at a time: a second undo lists what the first one left.
    await inTurn(fileIn(rootId, ''), restore).catch(() => {});
    // One that failed may have made the file's folder.
    await reloadTree();
  }

  return {
    handleCreate,
    handleRename,
    handleDelete,
    handleClean,
    handleUndo,
  };
}
