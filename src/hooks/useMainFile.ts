import { useCallback, useState } from 'react';
import { emit } from '../lib/events';
import { resolveMainFileTauri, setMainFile } from '../lib/mainFile.tauri';
import { joinPath } from '../lib/paths';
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

  const resolveMain = useCallback(async (r: string, rootId: string, opened: string | null) => {
    const res = await resolveMainFileTauri(rootId, opened);
    // A resolve for a root that is no longer open never touches the open
    // project's main file.
    if (r !== workspace.get().project?.root) return null;
    setMainFileState(res.mainFile);
    setMainSource(res.source);
    setMainCandidates(res.candidates);
    return res.mainFile;
  }, []);

  // The main file someone chose, in this window or not: it wins over any resolved.
  const root = useWorkspace((w) => w.project?.root);
  const projectId = useWorkspace((w) => w.project?.rootId);
  const chosen = useSession((s) => (projectId ? s.get(projectId)?.main : null));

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

  const shown =
    root && chosen
      ? { mainFile: joinPath(root, chosen), mainSource: 'config', mainCandidates: [] }
      : { mainFile, mainSource, mainCandidates };
  return { ...shown, clearMain, resolveMain, chooseMain };
}
