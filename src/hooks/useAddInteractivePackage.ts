// useAddInteractivePackage — the action behind "Add it to the project": the
// bundled maleficium-interactive.sty goes beside the main file a compile
// missed it for, the file tree shows it, and the document compiles again.

import { useCallback } from 'react';
import { addInteractivePackage, INTERACTIVE_PACKAGE } from '../lib/compile';
import { errorText } from '../lib/errorText';
import { relInProject, workspace } from '../lib/workspace';
import { useLatest } from './useLatest';

const couldNot = `could not add ${INTERACTIVE_PACKAGE}`;

export function useAddInteractivePackage(deps: {
  compile: () => Promise<void>;
  reloadTree: (root: string) => Promise<unknown>;
}) {
  const latest = useLatest(deps);
  return useCallback(
    async (target: string) => {
      const { project } = workspace.get();
      const mainRel = relInProject(workspace.get(), target);
      if (!project || mainRel == null) {
        workspace.setStatus(`${couldNot}: ${target} is not in the open project`);
        return;
      }
      try {
        await addInteractivePackage(project.rootId, mainRel);
      } catch (e) {
        workspace.setStatus(`${couldNot}: ${errorText(e, 120)}`);
        return;
      }
      await latest.current.reloadTree(project.root);
      await latest.current.compile();
    },
    [latest],
  );
}
