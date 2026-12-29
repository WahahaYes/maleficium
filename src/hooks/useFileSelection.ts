import { useCallback, useRef } from 'react';
import { errorText } from '../lib/errorText';
import { isPreviewable, LARGE_FILE_BYTES, loadTex } from '../lib/files';
import { partsOf, relOf, type ProjectFile } from '../lib/projectFile';
import { saveOpen } from '../lib/saveOpen';
import { request } from '../lib/service.tauri';
import { tell } from '../lib/tell';
import { inOpenProject, workspace } from '../lib/workspace';

// Switching the open file: persist the one being left, then show a preview,
// a kept buffer, a large-file placeholder, or the file read from disk. The
// workspace is read after every await, never held across one.
export function useFileSelection() {
  // Latest tree selection wins: rapid clicks resolve out of order otherwise.
  const selectTokenRef = useRef(0);

  const handleSelect = useCallback(async (path: ProjectFile) => {
    // One of a project that was left takes no turn from a click in this one.
    if (!inOpenProject(path)) return;
    const selectToken = ++selectTokenRef.current;
    /** Another file was clicked, or another project opened, since. */
    const stale = () => selectToken !== selectTokenRef.current || !inOpenProject(path);
    // Persist current buffer before switching (dirty survives switch via map).
    const leaving = workspace.get().active?.path;
    // One that cannot be saved stays unsaved, and the log says why.
    if (leaving && path !== leaving && workspace.get().buffers.get(leaving)?.dirty)
      await saveOpen(leaving).catch(() => {});
    if (stale()) return;
    // Non-text files never enter the editor: rich preview surface instead.
    if (isPreviewable(path)) {
      workspace.activate(path, 'preview');
      return;
    }
    // Reuse preserved buffer without re-reading.
    if (workspace.get().buffers.has(path)) {
      workspace.activate(path, 'text');
      return;
    }
    try {
      const info = await request('fileStat', partsOf(path));
      // A read would open a project that has closed again.
      if (stale()) return;
      if ((info?.size ?? 0) > LARGE_FILE_BYTES) {
        workspace.activate(path, 'large');
        return;
      }
      const content = await loadTex(path);
      if (stale()) return;
      workspace.openBuffer(path, content);
    } catch (e) {
      if (!stale()) tell(`Could not open ${relOf(path)}: ${errorText(e)}`);
    }
  }, []);
  return handleSelect;
}
