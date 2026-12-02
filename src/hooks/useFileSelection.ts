import { useCallback, useRef } from 'react';
import { emit, errorText } from '../lib/events';
import { fs } from '../lib/fs-provider';
import { hasDir } from '../lib/paths';
import { isPreviewable, LARGE_FILE_BYTES, loadTex, saveTex } from '../lib/files';
import type { RecordOutcome } from '../lib/history';
import { workspace } from '../lib/workspace';

// Switching the open file: persist the one being left, then show a preview,
// a kept buffer, a large-file placeholder, or the file read from disk. The
// workspace is read after every await, never held across one.
export function useFileSelection({
  noteSavedRevision,
  resolveMain,
}: {
  noteSavedRevision: (path: string, outcome: RecordOutcome) => Promise<void>;
  resolveMain: (root: string, rootId: string, opened: string | null) => Promise<string | null>;
}) {
  // Latest tree selection wins: rapid clicks resolve out of order otherwise.
  const selectTokenRef = useRef(0);

  const resolveMainFor = useCallback(
    (path: string) => {
      const { project } = workspace.get();
      if (project && path.endsWith('.tex')) void resolveMain(project.root, project.rootId, path);
    },
    [resolveMain],
  );

  const handleSelect = useCallback(
    async (path: string) => {
      // Persist current buffer before switching (dirty survives switch via map).
      const leaving = workspace.get().active.path;
      if (hasDir(leaving) && path !== leaving) {
        const cur = workspace.get().buffers.get(leaving);
        if (cur?.dirty) {
          try {
            const outcome = await saveTex(leaving, cur.value, cur.disk);
            workspace.markSaved(leaving);
            await noteSavedRevision(leaving, outcome);
          } catch (e) {
            // The buffer stays dirty; say the save did not happen.
            emit({
              scope: 'fs',
              kind: 'error',
              actor: 'user',
              message: `save failed: ${leaving} (${errorText(e, 120)})`,
              event: {
                action: 'file.save-failed',
                path: leaving,
                trigger: 'switch',
                error: errorText(e),
              },
            });
          }
        }
      }
      const selectToken = ++selectTokenRef.current;
      // Non-text files never enter the editor: rich preview surface instead.
      if (isPreviewable(path)) {
        if (selectToken !== selectTokenRef.current) return; // stale click lost the race
        workspace.activate(path, 'preview');
        workspace.setStatus('previewing ' + path);
        emit({
          scope: 'fs',
          kind: 'info',
          actor: 'user',
          message: 'previewing ' + path,
          event: { action: 'file.preview', path },
        });
        return;
      }
      // Reuse preserved buffer without re-reading.
      const kept = workspace.get().buffers.get(path);
      if (kept) {
        if (selectToken !== selectTokenRef.current) return; // stale click lost the race
        workspace.activate(path, 'text');
        workspace.setStatus('switched ' + path + (kept.dirty ? ' (unsaved changes)' : ''));
        emit({
          scope: 'fs',
          kind: 'info',
          actor: 'user',
          message: 'switched ' + path,
          event: { action: 'file.switch', path, dirty: kept.dirty },
        });
        resolveMainFor(path);
        return;
      }
      emit({
        scope: 'fs',
        kind: 'progress',
        actor: 'user',
        message: 'loading ' + path,
        event: { action: 'file.load', path },
      });
      workspace.setStatus('loading ' + path);
      try {
        const info = await fs().stat(path);
        const size = info?.size ?? 0;
        if (size > LARGE_FILE_BYTES) {
          if (selectToken !== selectTokenRef.current) return; // stale click lost the race
          workspace.activate(path, 'large');
          workspace.setStatus(`large file (${Math.round(size / 1024)}KB) — preview only`);
          emit({
            scope: 'fs',
            kind: 'warn',
            actor: 'user',
            message: `large file placeholder ${path} (${size}B)`,
            event: { action: 'file.too-large', path, bytes: size },
          });
          return;
        }
        const content = await loadTex(path);
        if (selectToken !== selectTokenRef.current) return; // stale load: drop, keep newest
        workspace.openBuffer(path, content);
        workspace.setStatus('loaded ' + path);
        emit({
          scope: 'fs',
          kind: 'success',
          actor: 'user',
          message: 'loaded ' + path,
          event: { action: 'file.open', path, chars: content.length },
        });
        resolveMainFor(path);
      } catch (e) {
        workspace.setStatus('load failed: ' + errorText(e, 120));
        emit({
          scope: 'fs',
          kind: 'error',
          actor: 'user',
          message: 'load failed ' + path,
          event: { action: 'file.load-failed', path, error: errorText(e) },
        });
      }
    },
    [noteSavedRevision, resolveMainFor],
  );
  return handleSelect;
}
