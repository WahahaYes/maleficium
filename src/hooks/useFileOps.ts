// useFileOps.ts — create, rename, reload, delete, clean, and undo-delete.
//
// Deletes go to the app-local trash and stay undoable; nothing is removed
// in place. The service marks every mutation as an own write, so the project
// watcher never echoes one back as an external change.

import { errorText } from '../lib/errorText';
import { createFile, renamePath, saveFailure } from '../lib/files';
import { moveToTrash, undoTrash } from '../lib/trash';
import { outputsClean } from '../lib/compile';
import { sourceFor } from '../lib/preview-bus';
import { changeFiles, inTurn, saveOpen } from '../lib/saveOpen';
import type { FileHistory } from '../lib/file-history';
import { workspace } from '../lib/workspace';

export interface UseFileOpsDeps {
  mainFile: string | null;
  trash: FileHistory;
  reloadTree: (r: string, deep?: boolean) => Promise<unknown>;
  handleSelect: (path: string) => Promise<void>;
}

export function useFileOps(deps: UseFileOpsDeps) {
  const { mainFile, trash, reloadTree, handleSelect } = deps;

  async function handleCreate(dirPath: string, name: string) {
    try {
      const full = await createFile(dirPath, name);
      const root = workspace.get().project?.root;
      if (root) await reloadTree(root, false);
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
      if (root) await reloadTree(root, false);
    } catch (e) {
      workspace.setStatus('rename failed: ' + errorText(e, 120));
    }
  }

  async function handleDelete(path: string) {
    const { project } = workspace.get();
    if (!project) return;
    const { root, rootId: projectId } = project;
    const unsaved = () => workspace.get().buffers.get(path)?.dirty;
    const remove = async () => {
      // Typed while this waited for its turn.
      if (unsaved()) return null;
      const moved = await moveToTrash(trash, projectId, root, path);
      if (moved.ok) workspace.drop(path);
      return moved.ok ? moved : { ok: false, error: errorText(moved.error, 120) };
    };
    const r = await changeFiles(async () => {
      for (;;) {
        try {
          // Undo Delete puts back what the disk holds.
          if (unsaved()) await saveOpen(path);
        } catch (e) {
          return { ok: false, error: saveFailure(path, e) };
        }
        const removed = await inTurn(path, remove);
        if (removed) return removed;
      }
    });
    if (r.ok) {
      workspace.setStatus(`deleted ${path} (Edit → Undo Delete restores it)`);
      const current = workspace.get().project?.root;
      if (current) await reloadTree(current);
    } else {
      workspace.setStatus('delete failed: ' + r.error);
    }
  }

  async function handleClean() {
    const { project: open, active } = workspace.get();
    const target = mainFile ?? active?.path ?? null;
    const project = open ? [{ rootId: open.rootId, path: open.root }] : [];
    const src = target ? sourceFor(target, project) : null;
    if (!src) {
      workspace.setStatus('Clean: nothing to clean (no project file)');
      return;
    }
    // The backend owns the outdir: Clean names the main file, never a path.
    const r = await outputsClean(src.rootId, src.mainRel);
    if (r.ok) {
      workspace.setStatus(
        r.removed > 0 ? `Cleaned ${src.mainRel} (${r.removed} files)` : 'Clean: already clean',
      );
      const root = workspace.get().project?.root;
      if (root) await reloadTree(root, false);
    } else {
      workspace.setStatus('Clean failed: ' + errorText(r.error, 120));
    }
  }

  async function handleUndo() {
    const projectId = workspace.get().project?.rootId;
    if (!projectId) return;
    const list = trash.list();
    const entry = list[list.length - 1];
    const r = await undoTrash(trash, projectId);
    if (r.ok) {
      workspace.setStatus('restored ' + (entry?.originalPath ?? 'from trash'));
    } else {
      workspace.setStatus('undo failed: ' + errorText(r.error, 120));
    }
    // One that failed may have made the file's folder.
    const root = workspace.get().project?.root;
    if (root) await reloadTree(root);
  }

  return {
    handleCreate,
    handleRename,
    handleDelete,
    handleClean,
    handleUndo,
  };
}
