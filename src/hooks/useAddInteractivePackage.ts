// useAddInteractivePackage — the action behind "Add it to the project": the
// bundled maleficium-interactive.sty goes beside the main file a compile
// missed it for, the file tree shows it, and the document compiles again.

import { useCallback } from 'react';
import { addInteractivePackage, INTERACTIVE_PACKAGE } from '../lib/compile';
import { errorText } from '../lib/errorText';
import type { ProjectFile } from '../lib/projectFile';
import { inOpenProject, workspace } from '../lib/workspace';
import { useLatest } from './useLatest';

const couldNot = `could not add ${INTERACTIVE_PACKAGE}`;

export function useAddInteractivePackage(deps: {
  compile: () => Promise<void>;
  reloadTree: () => Promise<unknown>;
}) {
  const latest = useLatest(deps);
  return useCallback(
    async (target: ProjectFile) => {
      try {
        await addInteractivePackage(target);
      } catch (e) {
        workspace.setStatus(`${couldNot}: ${errorText(e, 120)}`);
        return;
      }
      if (!inOpenProject(target)) return;
      await latest.current.reloadTree();
      await latest.current.compile();
    },
    [latest],
  );
}
