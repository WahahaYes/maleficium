import { useCallback, useEffect, useRef, useState } from 'react';
import { resolveMainFileTauri, setMainFile } from '../lib/mainFile.tauri';
import { workspace } from '../lib/workspace';
import { useSession } from './useSession';
import { useWorkspace } from './useWorkspace';

// The open project's main file: what resolved it, the tie-break candidates,
// and the commands that change it.
export function useMainFile() {
  const [mainFile, setMainFileState] = useState<string | null>(null);
  const [mainSource, setMainSource] = useState('');
  const [mainCandidates, setMainCandidates] = useState<string[]>([]);

  /**
   * What a scan that finds several files goes by: the one a magic comment named
   * for the file last opened, the project's own one, also while it is gone, and
   * the one showing.
   */
  const known = useRef<{ magic?: string; own?: string; shown?: string }>({});

  const clearMain = useCallback(() => {
    known.current = {};
    setMainFileState(null);
    setMainSource('');
    setMainCandidates([]);
  }, []);

  /** The newest resolve: an older one that answers late changes nothing. */
  const newest = useRef(0);
  const resolve = useCallback(
    async (r: string, rootId: string, opened: string | null, again: boolean) => {
      const turn = ++newest.current;
      const res = await resolveMainFileTauri(rootId, opened);
      // A resolve for a root that is no longer open never touches the open
      // project's main file.
      if (r !== workspace.get().project?.root) return null;
      if (turn !== newest.current) return res.mainFile;
      const { source, candidates } = res;
      const k = known.current;
      if (!again) k.magic = undefined;
      // A file that came does not change what Compile builds.
      const kept = [k.magic, k.own, k.shown].find((f) => f && candidates.includes(f));
      const main = (source === 'scan' && kept) || res.mainFile;
      k.shown = main ?? undefined;
      if (source === 'magic') k.magic = k.shown;
      else if (source === 'config' || !k.own) k.own = k.shown;
      setMainFileState(main);
      setMainSource(source);
      setMainCandidates(candidates);
      return main;
    },
    [],
  );
  const resolveMain = useCallback(
    (r: string, rootId: string, opened: string | null) => resolve(r, rootId, opened, false),
    [resolve],
  );

  /** Resolve again: a file came, went or was renamed. */
  const refreshMain = useCallback(() => {
    const { project, active } = workspace.get();
    if (!project) return;
    const opened = active?.kind === 'text' ? active.path : null;
    void resolve(project.root, project.rootId, opened, true);
  }, [resolve]);

  // Someone chose a main file, in this window or not.
  const projectId = useWorkspace((w) => w.project?.rootId);
  const chosen = useSession((s) => (projectId ? s.get(projectId)?.main : null));
  useEffect(() => {
    if (chosen) refreshMain();
  }, [chosen, refreshMain]);

  /** Choose `path` as the project's main file. */
  async function chooseMain(path: string) {
    const { project } = workspace.get();
    if (!project) return;
    await setMainFile(project.rootId, project.root, path);
    workspace.setStatus('main file: ' + path);
  }

  return {
    mainFile,
    mainSource,
    mainCandidates,
    clearMain,
    resolveMain,
    refreshMain,
    chooseMain,
  };
}
