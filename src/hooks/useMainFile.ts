import { fileIn, partsOf, type ProjectFile } from '../lib/projectFile';
import { request } from '../lib/service.tauri';
import { inOpenProject } from '../lib/workspace';
import { heardMain, useSession } from './useSession';
import { useWorkspace } from './useWorkspace';

/** Choose `file` as the open project's main file. */
async function chooseMain(file: ProjectFile) {
  // Another project was opened since the file was picked.
  if (!inOpenProject(file)) return;
  try {
    heardMain(partsOf(file).rootId, await request('mainSet', partsOf(file)));
  } catch {
    // The log says why.
  }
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
