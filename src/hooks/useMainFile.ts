import { useCallback, useState } from 'react';
import { emit } from '../lib/events';
import { hasDir } from '../lib/paths';
import { resolveMainFileTauri, setMainFile } from '../lib/mainFile.tauri';
import { workspace } from '../lib/workspace';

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

  /** Make the open file the main file. */
  async function setMainToOpenFile(fileName: string) {
    const { project } = workspace.get();
    if (!project || !hasDir(fileName)) return;
    await setMainFile(project.rootId, project.root, fileName);
    const m = await resolveMain(project.root, project.rootId, fileName);
    workspace.setStatus('main file: ' + (m ?? '(none)'));
    emit({
      scope: 'fs',
      kind: 'success',
      actor: 'user',
      message: 'main file set: ' + (m ?? '(none)'),
      event: { action: 'main.set', mainFile: m },
    });
  }

  /** Make `path` the main file (tree double-click or context menu). */
  async function setMainToPath(path: string) {
    const { project } = workspace.get();
    if (!project) return;
    await setMainFile(project.rootId, project.root, path);
    const m = await resolveMain(project.root, project.rootId, path);
    workspace.setStatus('main file: ' + (m ?? '(none)'));
    emit({
      scope: 'fs',
      kind: 'success',
      actor: 'user',
      message: 'main file set: ' + (m ?? '(none)'),
      event: { action: 'main.set', mainFile: m },
    });
  }

  // Main-file tie-break: the scan found >1 `\documentclass` and picked the
  // first. Choosing here writes the explicit association, so the tie never
  // reappears for this project.
  async function pickMain(path: string) {
    const { project } = workspace.get();
    if (!project) return;
    await setMainFile(project.rootId, project.root, path);
    await resolveMain(project.root, project.rootId, path);
    emit({
      scope: 'fs',
      kind: 'success',
      actor: 'user',
      message: 'main file set: ' + path,
      event: { action: 'main.set', mainFile: path },
    });
  }

  return {
    mainFile,
    mainSource,
    mainCandidates,
    setMainFileState,
    clearMain,
    resolveMain,
    setMainToOpenFile,
    setMainToPath,
    pickMain,
  };
}
