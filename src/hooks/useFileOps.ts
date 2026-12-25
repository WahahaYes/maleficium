// useFileOps.ts — create, rename, reload, delete, clean, and undo-delete.
//
// Deletes go to the app-local trash and stay undoable; nothing is removed
// in place. The service marks every mutation as an own write, so the project
// watcher never echoes one back as an external change.

import { errorText } from '../lib/errorText';
import { createFile, renamePath } from '../lib/files';
import { moveToTrash, undoTrash } from '../lib/trash';
import { outputsClean } from '../lib/compile';
import { sourceFor } from '../lib/preview-bus';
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
      const full = await renamePath(oldPath, newName);
      workspace.rename(oldPath, full);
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
    const r = await moveToTrash(trash, projectId, root, path);
    if (r.ok) {
      workspace.setStatus(`deleted ${path} (Edit → Undo Delete restores it)`);
      workspace.drop(path);
      const current = workspace.get().project?.root;
      if (current) await reloadTree(current);
    } else {
      workspace.setStatus('delete failed: ' + errorText(r.error, 120));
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
