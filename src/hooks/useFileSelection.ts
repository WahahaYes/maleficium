import { useCallback, useRef } from 'react';
import { errorText } from '../lib/errorText';
import { fs } from '../lib/fs-provider';
import { isPreviewable, LARGE_FILE_BYTES, loadTex, saveFailure } from '../lib/files';
import { saveOpen } from '../lib/saveOpen';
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
      const selectToken = ++selectTokenRef.current;
      const { project } = workspace.get();
      /** Another file was clicked, or another project opened, since. */
      const stale = () =>
        selectToken !== selectTokenRef.current ||
        project?.rootId !== workspace.get().project?.rootId;
      // Persist current buffer before switching (dirty survives switch via map).
      const leaving = workspace.get().active?.path;
      let unsaved: string | null = null;
      if (leaving && path !== leaving) {
        if (workspace.get().buffers.get(leaving)?.dirty) {
          try {
            await saveOpen(leaving);
            await refreshRevisionCount(leaving);
          } catch (e) {
            unsaved = saveFailure(leaving, e);
          }
        }
      }
      // A file left with unsaved text is said in place of the switch.
      const say = (text: string) => workspace.setStatus(unsaved ?? text);
      if (stale()) return;
      // Non-text files never enter the editor: rich preview surface instead.
      if (isPreviewable(path)) {
        workspace.activate(path, 'preview');
        say('previewing ' + path);
        return;
      }
      // Reuse preserved buffer without re-reading.
      const kept = workspace.get().buffers.get(path);
      if (kept) {
        workspace.activate(path, 'text');
        say('switched ' + path + (kept.dirty ? ' (unsaved changes)' : ''));
        resolveMainFor(path);
        return;
      }
      say('loading ' + path);
      try {
        const info = await fs().stat(path);
        // A read would open a project that has closed again.
        if (stale()) return;
        const size = info?.size ?? 0;
        if (size > LARGE_FILE_BYTES) {
          workspace.activate(path, 'large');
          say(`large file (${Math.round(size / 1024)}KB) — preview only`);
          return;
        }
        const content = await loadTex(path);
        if (stale()) return;
        workspace.openBuffer(path, content);
        say('loaded ' + path);
        resolveMainFor(path);
      } catch (e) {
        if (stale()) return;
        const failed = 'load failed: ' + errorText(e, 120);
        workspace.setStatus(unsaved ? `${unsaved}; ${failed}` : failed);
      }
    },
    [refreshRevisionCount, resolveMainFor],
  );
  return handleSelect;
}
