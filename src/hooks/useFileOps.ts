// useFileOps.ts — create, rename, reload, delete, clean, and undo-delete.
//
// Deletes go to the app-local trash and stay undoable; nothing is removed
// in place. Core marks every mutation as an own write, so the project
// watcher never echoes one back as an external change.

import { emit, emitFailure } from '../lib/events';
import { createFile, renamePath } from '../lib/files';
import { moveToTrash, undoTrash } from '../lib/trash';
import { cleanOutputs } from '../lib/compile';
import { sourceFor, type SessionRoot } from '../lib/preview-bus';
import type { FileHistory } from '../lib/file-history';
import { hasDir } from '../lib/paths';
import { workspace } from '../lib/workspace';

export interface UseFileOpsDeps {
  scratch: SessionRoot | null;
  mainFile: string | null;
  trash: FileHistory;
  reloadTree: (r: string, deep?: boolean) => Promise<void>;
  handleSelect: (path: string) => Promise<void>;
}

export function useFileOps(deps: UseFileOpsDeps) {
  const { scratch, mainFile, trash, reloadTree, handleSelect } = deps;

  async function handleCreate(dirPath: string, name: string) {
    try {
      const full = await createFile(dirPath, name);
      emit({
        scope: 'fs',
        kind: 'success',
        actor: 'user',
        message: 'created ' + full,
        event: { action: 'file.create', path: full },
      });
      const root = workspace.get().project?.root;
      if (root) await reloadTree(root, false);
      await handleSelect(full);
    } catch (e) {
      emitFailure('fs', 'user', 'create failed', e, {
        action: 'file.create-failed',
        dir: dirPath,
        name,
      });
    }
  }

  async function handleRename(oldPath: string, newName: string) {
    try {
      const full = await renamePath(oldPath, newName);
      workspace.rename(oldPath, full);
      emit({
        scope: 'fs',
        kind: 'success',
        actor: 'user',
        message: `renamed to ${full}`,
        event: { action: 'file.rename', from: oldPath, to: full },
      });
      const root = workspace.get().project?.root;
      if (root) await reloadTree(root, false);
    } catch (e) {
      emitFailure('fs', 'user', 'rename failed', e, {
        action: 'file.rename-failed',
        from: oldPath,
      });
    }
  }

  async function handleDelete(path: string) {
    const { project } = workspace.get();
    if (!project) return;
    const { root, rootId: projectId } = project;
    const r = await moveToTrash(trash, projectId, root, path);
    if (r.ok) {
      emit({
        scope: 'fs',
        kind: 'success',
        actor: 'user',
        message: `deleted ${path} (Edit → Undo Delete restores it)`,
        event: { action: 'file.delete', path },
      });
      workspace.drop(path);
      const current = workspace.get().project?.root;
      if (current) await reloadTree(current);
    } else {
      emit({
        scope: 'fs',
        kind: 'error',
        actor: 'user',
        message: 'delete failed: ' + (r.error ?? '').slice(0, 120),
        event: { action: 'file.delete-failed', path, error: (r.error ?? '').slice(0, 200) },
      });
    }
  }

  async function handleClean() {
    const { project: open, active } = workspace.get();
    const target = mainFile ?? (hasDir(active.path) ? active.path : null);
    const project = open ? [{ rootId: open.rootId, path: open.root }] : [];
    const src = target ? sourceFor(target, scratch ? [...project, scratch] : project) : null;
    if (!src) {
      emit({
        scope: 'compile',
        kind: 'warn',
        actor: 'user',
        message: 'Clean: nothing to clean (no project file)',
        event: { action: 'compile.clean', removed: 0, reason: 'no-project-file' },
      });
      return;
    }
    // The backend owns the outdir: Clean names the main file, never a path.
    const r = await cleanOutputs(src.rootId, src.mainRel);
    if (r.ok) {
      emit({
        scope: 'compile',
        kind: r.removed > 0 ? 'success' : 'info',
        actor: 'user',
        message:
          r.removed > 0 ? `Cleaned ${src.mainRel} (${r.removed} files)` : 'Clean: already clean',
        event: { action: 'compile.clean', target: src.mainRel, removed: r.removed },
      });
      const root = workspace.get().project?.root;
      if (root) await reloadTree(root, false);
    } else {
      emit({
        scope: 'compile',
        kind: 'error',
        actor: 'user',
        message: 'Clean failed: ' + (r.error ?? '').slice(0, 120),
        event: {
          action: 'compile.clean-failed',
          target: src.mainRel,
          error: (r.error ?? '').slice(0, 200),
        },
      });
    }
  }

  async function handleUndo() {
    const projectId = workspace.get().project?.rootId;
    if (!projectId) return;
    const list = trash.list();
    const entry = list[list.length - 1];
    const r = await undoTrash(trash, projectId);
    if (r.ok) {
      emit({
        scope: 'fs',
        kind: 'success',
        actor: 'user',
        message: 'restored ' + (entry?.originalPath ?? 'from trash'),
        event: { action: 'file.undo-delete', path: entry?.originalPath ?? null },
      });
      const root = workspace.get().project?.root;
      if (root) await reloadTree(root);
    } else {
      emit({
        scope: 'fs',
        kind: 'error',
        actor: 'user',
        message: 'undo failed: ' + (r.error ?? '').slice(0, 120),
        event: { action: 'file.undo-delete-failed', error: (r.error ?? '').slice(0, 200) },
      });
    }
  }

  return {
    handleCreate,
    handleRename,
    handleDelete,
    handleClean,
    handleUndo,
  };
}
