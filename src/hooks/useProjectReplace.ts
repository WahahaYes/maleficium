import { useCallback, useState } from 'react';
import type { Query } from '../lib/generated/index';
import { fileIn, relOf, type ProjectFile } from '../lib/projectFile';
import { changeFiles, wrote } from '../lib/saveOpen';
import { request } from '../lib/service.tauri';
import { saveAll } from './useBufferManager';
import { useWorkspace } from './useWorkspace';

// Project-wide search and replace, plus the one-step undo of the last replace.
export function useProjectReplace({
  mainFile,
  syncOverlays,
  checkExternal,
}: {
  mainFile: ProjectFile | null;
  /** Gives the index the unsaved buffers as they are now. */
  syncOverlays: () => Promise<void>;
  /** Has the open documents among `paths` take what the disk holds. */
  checkExternal: (paths: readonly ProjectFile[]) => Promise<void>;
}) {
  const projectId = useWorkspace((s) => s.project?.rootId ?? null);
  const runSearch = useCallback(
    async (q: Query) => {
      if (!projectId) throw new Error('no project open');
      await syncOverlays();
      const mainRel = mainFile && relOf(mainFile);
      return request('searchText', { rootId: projectId, query: q, mainRel, max: 1000 });
    },
    [projectId, mainFile, syncOverlays],
  );
  // The last replace, undoable in one step while it stands.
  const [lastReplace, setLastReplace] = useState<{
    batch: string;
    replacements: number;
    files: number;
  } | null>(null);
  const runPreview = useCallback(
    async (q: Query, replacement: string) => {
      if (!projectId) throw new Error('no project open');
      await syncOverlays();
      const mainRel = mainFile && relOf(mainFile);
      return request('replacePreview', { rootId: projectId, query: q, replacement, mainRel });
    },
    [projectId, mainFile, syncOverlays],
  );
  // The service changes the files on disk, so what is unsaved goes there first, and
  // the open documents then take what the disk holds. Null when a save failed.
  const onSaved = useCallback(
    async <T>(change: () => Promise<T>, changed: (done: T) => string[]) => {
      if (!projectId || (await saveAll()).length > 0) return null;
      await syncOverlays();
      const done = await changeFiles(change);
      wrote(projectId);
      await checkExternal(changed(done).map((rel) => fileIn(projectId, rel)));
      return done;
    },
    [projectId, syncOverlays, checkExternal],
  );
  const runApply = useCallback(
    async (token: string) => {
      if (!projectId) return;
      const apply = () => request('replaceApply', { rootId: projectId, token });
      const done = await onSaved(apply, (r) => r.written);
      if (!done) return;
      const { batch, replacements, written } = done;
      setLastReplace({ batch, replacements, files: written.length });
    },
    [projectId, onSaved],
  );
  const undoReplace = useCallback(async () => {
    if (!projectId || !lastReplace) return;
    const { batch } = lastReplace;
    try {
      const undo = () => request('replaceUndo', { rootId: projectId, batch });
      const done = await onSaved(undo, (r) => r.restored.map((f) => f.rel));
      if (done) setLastReplace((last) => (last?.batch === batch ? null : last));
    } catch {
      // The log says why.
    }
  }, [projectId, lastReplace, onSaved]);
  // A replace belongs to the project it ran in.
  const [replaceProject, setReplaceProject] = useState(projectId);
  if (projectId !== replaceProject) {
    setReplaceProject(projectId);
    setLastReplace(null);
  }
  return { lastReplace, runSearch, runPreview, runApply, undoReplace };
}
