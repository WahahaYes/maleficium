// useExternalChanges.ts — keep every open buffer honest about its file.
//
// Checked when the session says the file changed, when a save of it is refused,
// or by polling its stat in a project the session cannot watch: a clean buffer
// takes the disk content quietly, a dirty one raises a conflict the user
// resolves (reload, or keep their edits). Writes to a conflicted path are held
// until then. That the showing file, a preview included, is gone is said, until
// it is back.

import { useCallback, useEffect, useState } from 'react';
import { errorText } from '../lib/errorText';
import { decideExternal, holdWrites, onSaveRefused, restamped } from '../lib/externalChange';
import { loadTex } from '../lib/files';
import { partsOf, relOf, type ProjectFile } from '../lib/projectFile';
import { inTurn } from '../lib/saveOpen';
import { request } from '../lib/service.tauri';
import { openPaths, workspace } from '../lib/workspace';
import { useWorkspace } from './useWorkspace';

const STAT_POLL_MS = 2000;

export function useExternalChanges() {
  const buffers = useWorkspace((s) => s.buffers);
  const [conflicts, setConflicts] = useState<ProjectFile[]>([]);

  const checkOne = useCallback(async (path: ProjectFile) => {
    if (!openPaths(workspace.get()).includes(path)) return;
    const stat = await request('fileStat', partsOf(path)).catch(() => undefined);
    const gone = 'deleted on disk: ' + relOf(path);
    if (stat === null && workspace.get().active?.path === path) workspace.setStatus(gone);
    if (stat) workspace.unsay(gone);
    if (stat === null || !workspace.get().buffers.has(path)) return;
    let onDisk: string;
    try {
      onDisk = await loadTex(path);
    } catch {
      return;
    }
    const now = workspace.get().buffers.get(path);
    if (!now) return;
    const action = decideExternal(now, onDisk);
    if (action === 'none') return;
    if (action === 'sync') {
      workspace.acknowledgeDisk(path, onDisk);
    } else if (action === 'reload') {
      workspace.reload(path, onDisk);
    } else {
      holdWrites(path, true);
      setConflicts((c) => (c.includes(path) ? c : [...c, path]));
    }
  }, []);

  const check = useCallback(
    async (paths: readonly ProjectFile[]) => {
      await Promise.all(paths.map((path) => inTurn(path, () => checkOne(path))));
    },
    [checkOne],
  );

  useEffect(() => onSaveRefused((path) => void check([path])), [check]);

  const unwatched = useWorkspace((s) => s.project?.watched === false);
  useEffect(() => {
    if (!unwatched) return;
    const stamps = new Map<ProjectFile, string>();
    let busy = false;
    const timer = setInterval(() => {
      if (busy) return;
      busy = true;
      void restamped(openPaths(workspace.get()), stamps)
        .then(check)
        .finally(() => {
          busy = false;
        });
    }, STAT_POLL_MS);
    return () => clearInterval(timer);
  }, [unwatched, check]);

  // A conflict whose buffer closed or no longer differs has nothing to decide.
  const live = conflicts.filter((p) => buffers.get(p)?.dirty);
  if (live.length !== conflicts.length) setConflicts(live);
  // Writes to a conflicted path wait for the user's choice.
  useEffect(() => {
    for (const p of conflicts) holdWrites(p, true);
    return () => {
      for (const p of conflicts) holdWrites(p, false);
    };
  }, [conflicts]);

  /** Resolve the oldest open conflict. */
  const resolve = useCallback(
    async (choice: 'reload' | 'keep') => {
      const path = conflicts[0];
      if (!path) return;
      await inTurn(path, async () => {
        let onDisk: string;
        try {
          onDisk = await loadTex(path);
        } catch (e) {
          workspace.setStatus('reload failed: ' + errorText(e, 120));
          return;
        }
        holdWrites(path, false);
        setConflicts((c) => c.filter((p) => p !== path));
        if (choice === 'reload') {
          workspace.reload(path, onDisk);
          workspace.setStatus('reloaded ' + relOf(path));
        } else {
          workspace.acknowledgeDisk(path, onDisk);
          workspace.setStatus(
            `kept your edits to ${relOf(path)}; saving will replace the disk version`,
          );
        }
      });
    },
    [conflicts],
  );

  return { conflicts, checkExternal: check, resolveExternal: resolve };
}
