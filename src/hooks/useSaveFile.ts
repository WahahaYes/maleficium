import { useCallback, useEffect } from 'react';
import { changesDisk } from '../lib/buffers';
import { saveFailure, saveTex } from '../lib/files';
import { activeText, workspace } from '../lib/workspace';
import { useWorkspace } from './useWorkspace';

// Saving the open file: Ctrl+S, and the autosave that follows an edit.
// Returns the manual save.
export function useSaveFile({
  refreshRevisionCount,
  compileAfterSave,
}: {
  refreshRevisionCount: (path: string) => Promise<void>;
  /** Told of each save that changed the file: one that wrote what was on disk has nothing to build. */
  compileAfterSave: (path: string) => void;
}) {
  const fileName = useWorkspace((s) => s.active?.path ?? null);
  const buffers = useWorkspace((s) => s.buffers);
  const tex = useWorkspace(activeText);

  const save = useCallback(async () => {
    const { active, buffers } = workspace.get();
    if (!active) return;
    const fileName = active.path;
    const tex = activeText(workspace.get());
    if (active.kind === 'large') {
      workspace.setStatus('save blocked: large placeholder file is not loaded');
      return;
    }
    // A preview holds no text to save.
    if (active.kind !== 'text') return;
    try {
      const cur = buffers.get(fileName);
      const text = cur?.value ?? tex;
      await saveTex(fileName, text, cur?.disk);
      workspace.markSaved(fileName, text);
      await refreshRevisionCount(fileName);
      workspace.setStatus('saved ' + fileName);
      if (changesDisk(cur, text)) compileAfterSave(fileName);
    } catch (e) {
      // Refused (held for a conflict, or the file changed on disk) or failed:
      // the buffer stays dirty, and the user is told instead of nothing happening.
      workspace.setStatus(saveFailure(fileName, e));
    }
  }, [refreshRevisionCount, compileAfterSave]);

  useEffect(() => {
    if (!fileName) return;
    const t = setTimeout(() => {
      const cur = workspace.get().buffers.get(fileName);
      if (cur?.dirty) {
        saveTex(fileName, cur.value, cur.disk)
          .then(async () => {
            workspace.markSaved(fileName, cur.value);
            await refreshRevisionCount(fileName);
            if (changesDisk(cur, cur.value)) compileAfterSave(fileName);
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
