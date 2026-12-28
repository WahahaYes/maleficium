import { errorText } from '../lib/errorText';
import { fileIn, partsOf, relOf, type ProjectFile } from '../lib/projectFile';
import { request } from '../lib/service.tauri';
import { inOpenProject, workspace } from '../lib/workspace';
import { heardMain, useSession } from './useSession';
import { useWorkspace } from './useWorkspace';

/** Choose `file` as the main file of its project. Returns why it could not be recorded, or null. */
export async function setMainFile(file: ProjectFile): Promise<string | null> {
  try {
    heardMain(partsOf(file).rootId, await request('mainSet', partsOf(file)));
    return null;
  } catch (e) {
    return `main file not recorded: ${relOf(file)} (${errorText(e, 120)})`;
  }
}

/** Choose `file` as the open project's main file, and say so. */
async function chooseMain(file: ProjectFile) {
  // Another project was opened since the file was picked.
  if (!inOpenProject(file)) return;
  const failure = await setMainFile(file);
  workspace.setStatus(failure ?? 'main file: ' + relOf(file));
}

// The open project's main file, as the session has it, what resolved it and
// the tie-break candidates, and the command that chooses another.
export function useMainFile() {
  const rootId = useWorkspace((w) => w.project?.rootId);
  const main = useSession((s) => (rootId ? s.get(rootId)?.main : undefined));
  return {
    mainFile: rootId && main?.rel ? fileIn(rootId, main.rel) : null,
    mainSource: main?.source ?? 'none',
    mainCandidates: rootId ? (main?.candidates ?? []).map((rel) => fileIn(rootId, rel)) : [],
    chooseMain,
  };
}
