// useExternalChanges.ts — keep every open buffer honest about its file.
//
// Checked on each watch batch and whenever the window regains focus: a clean
// buffer takes the disk content quietly, a dirty one raises a conflict the
// user resolves (reload, or keep their edits). Writes to a conflicted path
// are held until then.

import { useCallback, useEffect, useState } from 'react';
import { emit, emitFailure } from '../lib/events';
import { decideExternal, holdWrites } from '../lib/externalChange';
import { loadTex } from '../lib/files';
import { workspace } from '../lib/workspace';
import { useWorkspace } from './useWorkspace';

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
        continue; // gone or unreadable: the delete path reports it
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

  // Missed or unavailable watch events: re-check everything open on focus.
  useEffect(() => {
    const onFocus = () => void check([...workspace.get().buffers.keys()]);
    window.addEventListener('focus', onFocus);
    return () => window.removeEventListener('focus', onFocus);
  }, [check]);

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
