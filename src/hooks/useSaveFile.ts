import { useCallback, useEffect } from 'react';
import type { ProjectFile } from '../lib/projectFile';
import { saveOpen } from '../lib/saveOpen';
import { activeText, workspace } from '../lib/workspace';
import { useWorkspace } from './useWorkspace';

// Saving the open file: Ctrl+S, and the autosave that follows an edit.
// Returns the manual save. `compileAfterSave` is told of each save that changed
// the file: one that wrote what was on disk has nothing to build.
export function useSaveFile(compileAfterSave: (path: ProjectFile) => void) {
  const fileName = useWorkspace((s) => s.active?.path ?? null);
  const buffers = useWorkspace((s) => s.buffers);
  const tex = useWorkspace(activeText);

  const save = useCallback(async () => {
    const { active } = workspace.get();
    // A preview holds no text to save.
    if (active?.kind !== 'text') return;
    const fileName = active.path;
    try {
      const changed = await saveOpen(fileName);
      // Renamed, deleted or closed while it waited for its turn.
      if (!workspace.get().buffers.has(fileName)) return;
      if (changed) compileAfterSave(fileName);
    } catch {
      // The buffer stays dirty. A dialog asks about a conflict, and the log
      // says why any other save failed.
    }
  }, [compileAfterSave]);

  useEffect(() => {
    if (!fileName) return;
    const t = setTimeout(() => {
      if (workspace.get().buffers.get(fileName)?.dirty) {
        saveOpen(fileName)
          .then((changed) => {
            if (!workspace.get().buffers.has(fileName)) return;
            if (changed) compileAfterSave(fileName);
          })
          .catch(() => {
            // The dirty flag stays, so the next edit retries.
          });
      }
    }, 1200);
    return () => clearTimeout(t);
  }, [tex, fileName, buffers, compileAfterSave]);

  return save;
}
