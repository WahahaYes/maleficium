// useExternalChanges.ts — keep every open buffer honest about its file.
//
// Checked when the session says the file changed, when a save of it is refused,
// or by polling its stat in a project the session cannot watch: a clean buffer
// takes the disk content quietly, a dirty one raises a conflict the user
// resolves (reload, or keep their edits). Writes to a conflicted path are held
// until then. That the showing file is gone is said.

import { useCallback, useEffect, useState } from 'react';
import { emit, emitFailure } from '../lib/events';
import { decideExternal, holdWrites, onSaveRefused, restamped } from '../lib/externalChange';
import { loadTex } from '../lib/files';
import { fs } from '../lib/fs-provider';
import { workspace } from '../lib/workspace';
import { useWorkspace } from './useWorkspace';

const STAT_POLL_MS = 2000;

export function useExternalChanges() {
  const buffers = useWorkspace((s) => s.buffers);
  const [conflicts, setConflicts] = useState<string[]>([]);

  const check = useCallback(async (paths: readonly string[]) => {
    for (const path of paths) {
      const buf = workspace.get().buffers.get(path);
      if (!buf) continue;
      let onDisk: string;
      try {
        onDisk = await loadTex(path);
      } catch {
        const shows = path === workspace.get().active?.path;
        if (
          shows &&
          (await fs()
            .stat(path)
            .catch(() => undefined)) === null
        ) {
          workspace.setStatus('deleted on disk: ' + path);
          emit({
            scope: 'fs',
            kind: 'warn',
            actor: 'system',
            message: 'deleted on disk: ' + path,
            event: { action: 'fs.external-delete', path },
          });
        }
        continue;
      }
      const now = workspace.get().buffers.get(path);
      if (!now) continue;
      const action = decideExternal(now, onDisk);
      if (action === 'none') continue;
      if (action === 'sync') {
        workspace.acknowledgeDisk(path, onDisk);
      } else if (action === 'reload') {
        workspace.reload(path, onDisk);
        emit({
          scope: 'fs',
          kind: 'info',
          actor: 'system',
          message: `reloaded ${path} (changed on disk, no unsaved edits)`,
          event: { action: 'file.reload', path, chars: onDisk.length },
        });
      } else {
        holdWrites(path, true);
        setConflicts((c) => (c.includes(path) ? c : [...c, path]));
        emit({
          scope: 'fs',
          kind: 'warn',
          actor: 'system',
          message: `changed on disk with unsaved edits: ${path}`,
          event: { action: 'file.external-conflict', path },
        });
      }
    }
  }, []);

  useEffect(() => onSaveRefused((path) => void check([path])), [check]);

  const unwatched = useWorkspace((s) => s.project?.watched === false);
  useEffect(() => {
    if (!unwatched) return;
    const stamps = new Map<string, string>();
    let busy = false;
    const timer = setInterval(() => {
      if (busy) return;
      busy = true;
      void restamped([...workspace.get().buffers.keys()], stamps)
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
      let onDisk: string;
      try {
        onDisk = await loadTex(path);
      } catch (e) {
        emitFailure('fs', 'user', 'reload failed', e, { action: 'file.reload-failed', path });
        return;
      }
      holdWrites(path, false);
      setConflicts((c) => c.filter((p) => p !== path));
      if (choice === 'reload') {
        workspace.reload(path, onDisk);
        emit({
          scope: 'fs',
          kind: 'success',
          actor: 'user',
          message: 'reloaded ' + path,
          event: { action: 'file.reload', path, chars: onDisk.length },
        });
      } else {
        workspace.acknowledgeDisk(path, onDisk);
        emit({
          scope: 'fs',
          kind: 'info',
          actor: 'user',
          message: `kept your edits to ${path}; saving will replace the disk version`,
          event: { action: 'file.keep-mine', path },
        });
      }
    },
    [conflicts],
  );

  return { conflicts, checkExternal: check, resolveExternal: resolve };
}
