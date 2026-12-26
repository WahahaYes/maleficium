import { useMemo } from 'react';
import { errorText } from '../lib/errorText';
import { joinPath, relUnder } from '../lib/paths';
import type { PreviewSource } from '../lib/preview-bus';
import { request } from '../lib/service.tauri';
import { workspace, type Project } from '../lib/workspace';
import { heardMain, useSession } from './useSession';
import { useWorkspace } from './useWorkspace';

/** Choose `path` as the main file of `project`. Returns why it could not be recorded, or null. */
export async function setMainFile(
  { rootId, root }: Pick<Project, 'rootId' | 'root'>,
  path: string,
): Promise<string | null> {
  try {
    heardMain(rootId, await request('mainSet', { rootId, rel: relUnder(root, path) ?? path }));
    return null;
  } catch (e) {
    return `main file not recorded: ${path} (${errorText(e, 120)})`;
  }
}

/** Choose `path` as the open project's main file, and say so. */
async function chooseMain(path: string) {
  const { project } = workspace.get();
  if (!project) return;
  const failure = await setMainFile(project, path);
  workspace.setStatus(failure ?? 'main file: ' + path);
}

// The open project's main file, as the session has it: its path, what resolved
// it and the tie-break candidates, and the command that chooses another.
export function useMainFile() {
  const rootId = useWorkspace((w) => w.project?.rootId);
  const root = useWorkspace((w) => w.project?.root);
  const main = useSession((s) => (rootId ? s.get(rootId)?.main : undefined));
  const mainRel = main?.rel;
  /** The main file in its project: a new object each time it changes. */
  const mainDoc = useMemo<PreviewSource | null>(
    () => (rootId && root && mainRel ? { rootId, rootPath: root, mainRel } : null),
    [rootId, root, mainRel],
  );
  return {
    mainFile: mainDoc && joinPath(mainDoc.rootPath, mainDoc.mainRel),
    mainDoc,
    mainSource: main?.source ?? 'none',
    mainCandidates: root ? (main?.candidates ?? []).map((rel) => joinPath(root, rel)) : [],
    chooseMain,
  };
}
