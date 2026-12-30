import { useCallback, useEffect } from 'react';
import { saveOpen } from '../lib/saveOpen';
import { activeText, workspace } from '../lib/workspace';
import { useWorkspace } from './useWorkspace';

// Saving the open file: Ctrl+S, and the autosave that follows an edit.
// Returns the manual save.
export function useSaveFile() {
  const fileName = useWorkspace((s) => s.active?.path ?? null);
  const buffers = useWorkspace((s) => s.buffers);
  const tex = useWorkspace(activeText);

  const save = useCallback(async () => {
    const { active } = workspace.get();
    // A preview holds no text to save.
    if (active?.kind !== 'text') return;
    await saveOpen(active.path).catch(() => {
      // The buffer stays dirty. A dialog asks about a conflict, and the log
      // says why any other save failed.
    });
  }, []);

  useEffect(() => {
    if (!fileName) return;
    const t = setTimeout(() => {
      if (workspace.get().buffers.get(fileName)?.dirty) {
        saveOpen(fileName).catch(() => {
          // The dirty flag stays, so the next edit retries.
        });
      }
    }, 1200);
    return () => clearTimeout(t);
  }, [tex, fileName, buffers]);

  return save;
}
