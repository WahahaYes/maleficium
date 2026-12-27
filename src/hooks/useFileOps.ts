// useFileOps.ts — create, rename, reload, delete, clean, and undo-delete.
//
// Deletes go to the app-local trash and stay undoable; nothing is removed
// in place. The service marks every mutation as an own write, so the project
// watcher never echoes one back as an external change.

import { errorText } from '../lib/errorText';
import { createFile, renamePath } from '../lib/files';
import { outputsClean } from '../lib/compile';
import type { PreviewSource } from '../lib/preview-bus';
import { changeFiles, inTurn, onceSaved } from '../lib/saveOpen';
import { joinPath, relUnder } from '../lib/paths';
import { request } from '../lib/service.tauri';
import { workspace } from '../lib/workspace';

export interface UseFileOpsDeps {
  mainDoc: PreviewSource | null;
  reloadTree: (r: string) => Promise<unknown>;
  handleSelect: (path: string) => Promise<void>;
  /** Has the open documents among `paths` take what the disk holds. */
  checkExternal: (paths: readonly string[]) => Promise<void>;
}

export function useFileOps(deps: UseFileOpsDeps) {
  const { mainDoc, reloadTree, handleSelect, checkExternal } = deps;

  async function handleCreate(dirPath: string, name: string) {
    try {
      const full = await createFile(dirPath, name);
      const root = workspace.get().project?.root;
      if (root) await reloadTree(root);
      await handleSelect(full);
    } catch (e) {
      workspace.setStatus('create failed: ' + errorText(e, 120));
    }
  }

  async function handleRename(oldPath: string, newName: string) {
    try {
      const rename = async () => {
        const to = await renamePath(oldPath, newName);
        workspace.rename(oldPath, to);
        return to;
      };
      // A save that landed after it would write the old file afresh.
      const full = await changeFiles(() => inTurn(oldPath, rename));
      workspace.setStatus('renamed to ' + full);
      const root = workspace.get().project?.root;
      if (root) await reloadTree(root);
    } catch (e) {
      workspace.setStatus('rename failed: ' + errorText(e, 120));
    }
  }

  async function handleDelete(path: string) {
    const { project } = workspace.get();
    if (!project) return;
    const { root, rootId } = project;
    const rel = relUnder(root, path);
    if (rel === null) {
      workspace.setStatus('delete failed: not in project: ' + path);
      return;
    }
    const remove = async () => {
      await request('fileTrash', { rootId, rel, confirm: rel });
      workspace.drop(path);
    };
    try {
      // Undo Delete puts back what the disk holds.
      await changeFiles(() => onceSaved(path, remove));
    } catch (e) {
      workspace.setStatus('delete failed: ' + String(e));
      return;
    }
    workspace.setStatus(`deleted ${path} (Edit → Undo Delete restores it)`);
    const current = workspace.get().project?.root;
    if (current) await reloadTree(current);
  }

  async function handleClean() {
    if (!mainDoc) {
      workspace.setStatus('Clean: nothing to clean (no main file)');
      return;
    }
    // The backend owns the outdir: Clean names the main file, never a path.
    const r = await outputsClean(mainDoc.rootId, mainDoc.mainRel);
    if (r.ok) {
      workspace.setStatus(
        r.removed > 0 ? `Cleaned ${mainDoc.mainRel} (${r.removed} files)` : 'Clean: already clean',
      );
      const root = workspace.get().project?.root;
      if (root) await reloadTree(root);
    } else {
      workspace.setStatus('Clean failed: ' + errorText(r.error, 120));
    }
  }

  async function handleUndo() {
    const { project } = workspace.get();
    if (!project) return;
    const { root, rootId } = project;
    // A call that names a closed project opens it again.
    const isOpen = () => workspace.get().project?.rootId === rootId;
    const restore = async () => {
      if (!isOpen()) return;
      const [newest] = await request('trashList', { rootId });
      if (!isOpen()) return;
      if (!newest) {
        workspace.setStatus('undo failed: nothing to undo');
        return;
      }
      const path = joinPath(root, await request('fileUndoTrash', { rootId, token: newest.token }));
      // It may still be open, with another text.
      await checkExternal([path]);
      workspace.setStatus('restored ' + path);
    };
    try {
      // One at a time: a second undo lists what the first one left.
      await inTurn(root, restore);
    } catch (e) {
      workspace.setStatus('undo failed: ' + errorText(e, 120));
    }
    // One that failed may have made the file's folder.
    const current = workspace.get().project?.root;
    if (current) await reloadTree(current);
  }

  return {
    handleCreate,
    handleRename,
    handleDelete,
    handleClean,
    handleUndo,
  };
}
