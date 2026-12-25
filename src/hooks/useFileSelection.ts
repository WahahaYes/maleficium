import { useCallback, useRef } from 'react';
import { errorText } from '../lib/errorText';
import { fs } from '../lib/fs-provider';
import { isPreviewable, LARGE_FILE_BYTES, loadTex, saveFailure, saveTex } from '../lib/files';
import { workspace } from '../lib/workspace';

// Switching the open file: persist the one being left, then show a preview,
// a kept buffer, a large-file placeholder, or the file read from disk. The
// workspace is read after every await, never held across one.
export function useFileSelection({
  refreshRevisionCount,
  resolveMain,
}: {
  refreshRevisionCount: (path: string) => Promise<void>;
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
      const leaving = workspace.get().active?.path;
      let unsaved: string | null = null;
      if (leaving && path !== leaving) {
        const cur = workspace.get().buffers.get(leaving);
        if (cur?.dirty) {
          try {
            await saveTex(leaving, cur.value, cur.disk);
            workspace.markSaved(leaving, cur.value);
            await refreshRevisionCount(leaving);
          } catch (e) {
            unsaved = saveFailure(leaving, e);
          }
        }
      }
      // A file left with unsaved text is said in place of the switch.
      const say = (text: string) => workspace.setStatus(unsaved ?? text);
      const selectToken = ++selectTokenRef.current;
      // Non-text files never enter the editor: rich preview surface instead.
      if (isPreviewable(path)) {
        if (selectToken !== selectTokenRef.current) return; // stale click lost the race
        workspace.activate(path, 'preview');
        say('previewing ' + path);
        return;
      }
      // Reuse preserved buffer without re-reading.
      const kept = workspace.get().buffers.get(path);
      if (kept) {
        if (selectToken !== selectTokenRef.current) return; // stale click lost the race
        workspace.activate(path, 'text');
        say('switched ' + path + (kept.dirty ? ' (unsaved changes)' : ''));
        resolveMainFor(path);
        return;
      }
      say('loading ' + path);
      try {
        const info = await fs().stat(path);
        const size = info?.size ?? 0;
        if (size > LARGE_FILE_BYTES) {
          if (selectToken !== selectTokenRef.current) return; // stale click lost the race
          workspace.activate(path, 'large');
          say(`large file (${Math.round(size / 1024)}KB) — preview only`);
          return;
        }
        const content = await loadTex(path);
        if (selectToken !== selectTokenRef.current) return; // stale load: drop, keep newest
        workspace.openBuffer(path, content);
        say('loaded ' + path);
        resolveMainFor(path);
      } catch (e) {
        const failed = 'load failed: ' + errorText(e, 120);
        workspace.setStatus(unsaved ? `${unsaved}; ${failed}` : failed);
      }
    },
    [refreshRevisionCount, resolveMainFor],
  );
  return handleSelect;
}
