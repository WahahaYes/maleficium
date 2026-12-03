// useAddInteractivePackage — the action behind "Add it to the project": the
// bundled maleficium-interactive.sty goes beside the main file a compile
// missed it for, the file tree shows it, and the document compiles again.

import { useCallback } from 'react';
import { addInteractivePackage, INTERACTIVE_PACKAGE } from '../lib/compile';
import { emit, emitFailure } from '../lib/events';
import { dirName, joinPath } from '../lib/paths';
import { relInProject, workspace } from '../lib/workspace';
import { useLatest } from './useLatest';

export function useAddInteractivePackage(deps: {
  compile: () => Promise<void>;
  reloadTree: (root: string) => Promise<void>;
}) {
  const latest = useLatest(deps);
  return useCallback(
    async (target: string) => {
      const { project } = workspace.get();
      const mainRel = relInProject(workspace.get(), target);
      if (!project || mainRel == null) {
        emitFailure(
          'fs',
          'user',
          `could not add ${INTERACTIVE_PACKAGE}`,
          `${target} is not in the open project`,
          { action: 'file.create-failed', dir: dirName(target), name: INTERACTIVE_PACKAGE },
          'warn',
        );
        return;
      }
      try {
        const rel = await addInteractivePackage(project.rootId, mainRel);
        emit({
          scope: 'fs',
          kind: 'success',
          actor: 'user',
          message: `added ${rel}`,
          event: { action: 'file.create', path: joinPath(project.root, rel) },
        });
      } catch (e) {
        emitFailure(
          'fs',
          'user',
          `could not add ${INTERACTIVE_PACKAGE}`,
          e,
          { action: 'file.create-failed', dir: dirName(target), name: INTERACTIVE_PACKAGE },
          'warn',
        );
        return;
      }
      await latest.current.reloadTree(project.root);
      await latest.current.compile();
    },
    [latest],
  );
}
