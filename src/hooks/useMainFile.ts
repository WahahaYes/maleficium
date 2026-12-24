import { useCallback, useEffect, useState } from 'react';
import { emit } from '../lib/events';
import { resolveMainFileTauri, setMainFile, type MainFileResolution } from '../lib/mainFile.tauri';
import { workspace } from '../lib/workspace';
import { useSession } from './useSession';
import { useWorkspace } from './useWorkspace';

// The open project's main file: what resolved it, the tie-break candidates,
// and the commands that change it.
export function useMainFile() {
  const [mainFile, setMainFileState] = useState<string | null>(null);
  const [mainSource, setMainSource] = useState('');
  const [mainCandidates, setMainCandidates] = useState<string[]>([]);

  const clearMain = useCallback(() => {
    setMainFileState(null);
    setMainSource('');
    setMainCandidates([]);
  }, []);

  /** Take the main file resolved for the project at `r`, unless another is open now. */
  const take = useCallback((r: string, res: MainFileResolution) => {
    if (r !== workspace.get().project?.root) return null;
    setMainFileState(res.mainFile);
    setMainSource(res.source);
    setMainCandidates(res.candidates);
    return res.mainFile;
  }, []);

  const resolveMain = useCallback(
    async (r: string, rootId: string, opened: string | null) =>
      take(r, await resolveMainFileTauri(rootId, opened)),
    [take],
  );

  // The main file someone chose, in this window or not.
  const root = useWorkspace((w) => w.project?.root ?? null);
  const projectId = useWorkspace((w) => w.project?.rootId ?? null);
  const chosen = useSession((s) => (projectId ? s.get(projectId)?.main : null));
  useEffect(() => {
    if (!root || !projectId || !chosen) return;
    void resolveMainFileTauri(projectId, null).then((res) => take(root, res));
  }, [root, projectId, chosen, take]);

  /** Choose `path` as the project's main file. */
  async function chooseMain(path: string) {
    const { project } = workspace.get();
    if (!project) return;
    await setMainFile(project.rootId, project.root, path);
    workspace.setStatus('main file: ' + path);
    emit({
      scope: 'fs',
      kind: 'success',
      actor: 'user',
      message: 'main file set: ' + path,
      event: { action: 'main.set', mainFile: path },
    });
  }

  return { mainFile, mainSource, mainCandidates, clearMain, resolveMain, chooseMain };
}
