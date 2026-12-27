import { useCallback, useEffect } from 'react';
import { saveFailure } from '../lib/files';
import { relOf, type ProjectFile } from '../lib/projectFile';
import { saveOpen } from '../lib/saveOpen';
import { activeText, workspace } from '../lib/workspace';
import { useWorkspace } from './useWorkspace';

// Saving the open file: Ctrl+S, and the autosave that follows an edit.
// Returns the manual save.
export function useSaveFile({
  refreshRevisionCount,
  compileAfterSave,
}: {
  refreshRevisionCount: (path: ProjectFile) => Promise<void>;
  /** Told of each save that changed the file: one that wrote what was on disk has nothing to build. */
  compileAfterSave: (path: ProjectFile) => void;
}) {
  const fileName = useWorkspace((s) => s.active?.path ?? null);
  const buffers = useWorkspace((s) => s.buffers);
  const tex = useWorkspace(activeText);

  const save = useCallback(async () => {
    const { active } = workspace.get();
    if (!active) return;
    const fileName = active.path;
    if (active.kind === 'large') {
      workspace.setStatus('save blocked: large placeholder file is not loaded');
      return;
    }
    // A preview holds no text to save.
    if (active.kind !== 'text') return;
    try {
      const changed = await saveOpen(fileName);
      // Renamed, deleted or closed while it waited for its turn.
      if (!workspace.get().buffers.has(fileName)) return;
      await refreshRevisionCount(fileName);
      workspace.setStatus('saved ' + relOf(fileName));
      if (changed) compileAfterSave(fileName);
    } catch (e) {
      // Refused (held for a conflict, or the file changed on disk) or failed:
      // the buffer stays dirty, and the user is told instead of nothing happening.
      workspace.setStatus(saveFailure(fileName, e));
    }
  }, [refreshRevisionCount, compileAfterSave]);

  useEffect(() => {
    if (!fileName) return;
    const t = setTimeout(() => {
      if (workspace.get().buffers.get(fileName)?.dirty) {
        saveOpen(fileName)
          .then(async (changed) => {
            if (!workspace.get().buffers.has(fileName)) return;
            await refreshRevisionCount(fileName);
            if (changed) compileAfterSave(fileName);
            workspace.setStatus('autosaved ' + new Date().toTimeString().slice(0, 8));
          })
          .catch((e) => {
            // The dirty flag stays, so the next edit retries.
            workspace.setStatus(saveFailure(fileName, e));
          });
      }
    }, 1200);
    return () => clearTimeout(t);
  }, [tex, fileName, buffers, refreshRevisionCount, compileAfterSave]);

  return save;
}
