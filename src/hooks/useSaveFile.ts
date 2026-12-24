import { useCallback, useEffect } from 'react';
import { errorText } from '../lib/errorText';
import { emit } from '../lib/events';
import { changesDisk } from '../lib/buffers';
import { saveTex } from '../lib/files';
import type { RecordOutcome } from '../lib/history';
import { activeText, workspace } from '../lib/workspace';
import { useWorkspace } from './useWorkspace';

// Saving the open file: Ctrl+S, and the autosave that follows an edit.
// Returns the manual save.
export function useSaveFile({
  noteSavedRevision,
}: {
  noteSavedRevision: (path: string, outcome: RecordOutcome) => Promise<void>;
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
      emit({
        scope: 'fs',
        kind: 'warn',
        actor: 'user',
        message: 'save blocked for large placeholder ' + fileName,
        event: { action: 'file.save-blocked', path: fileName, reason: 'large-placeholder' },
      });
      return;
    }
    // A preview holds no text to save.
    if (active.kind !== 'text') return;
    try {
      const cur = buffers.get(fileName);
      const text = cur?.value ?? tex;
      const outcome = await saveTex(fileName, text, cur?.disk);
      workspace.markSaved(fileName);
      await noteSavedRevision(fileName, outcome);
      workspace.setStatus('saved ' + fileName);
      emit({
        scope: 'fs',
        kind: 'success',
        actor: 'user',
        message: 'saved ' + fileName,
        event: {
          action: 'file.save',
          path: fileName,
          chars: text.length,
          mode: 'manual',
          changed: changesDisk(cur, text),
        },
      });
    } catch (e) {
      // Refused (held for a conflict, or the file changed on disk) or failed:
      // the buffer stays dirty, and the user is told instead of nothing happening.
      workspace.setStatus('save failed: ' + fileName);
      emit({
        scope: 'fs',
        kind: 'error',
        actor: 'user',
        message: `save failed: ${fileName} (${errorText(e, 120)})`,
        event: {
          action: 'file.save-failed',
          path: fileName,
          trigger: 'manual',
          error: errorText(e),
        },
      });
    }
  }, [noteSavedRevision]);

  useEffect(() => {
    if (!fileName) return;
    const t = setTimeout(() => {
      const cur = workspace.get().buffers.get(fileName);
      if (cur?.dirty) {
        saveTex(fileName, cur.value, cur.disk)
          .then(async (outcome) => {
            workspace.markSaved(fileName);
            await noteSavedRevision(fileName, outcome);
            emit({
              scope: 'fs',
              kind: 'info',
              actor: 'system',
              message: 'autosaved ' + fileName,
              event: {
                action: 'file.save',
                path: fileName,
                chars: cur.value.length,
                mode: 'auto',
                changed: changesDisk(cur, cur.value),
              },
            });
            workspace.setStatus('autosaved ' + new Date().toTimeString().slice(0, 8));
          })
          .catch((e) => {
            // The dirty flag stays, so the next edit retries.
            emit({
              scope: 'fs',
              kind: 'error',
              actor: 'system',
              message: `save failed: ${fileName} (${errorText(e, 120)})`,
              event: {
                action: 'file.save-failed',
                path: fileName,
                trigger: 'auto',
                error: errorText(e),
              },
            });
          });
      }
    }, 1200);
    return () => clearTimeout(t);
  }, [tex, fileName, buffers, noteSavedRevision]);

  return save;
}
