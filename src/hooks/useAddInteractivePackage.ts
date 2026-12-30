// useAddInteractivePackage — the action behind "Add it to the project": the
// bundled maleficium-interactive.sty goes beside the main file a compile
// missed it for, the file tree shows it, and the document compiles again.

import { useCallback } from 'react';
import { mainOf, type ProjectFile } from '../lib/projectFile';
import { request } from '../lib/service.tauri';
import { inOpenProject } from '../lib/workspace';
import { useLatest } from './useLatest';

export function useAddInteractivePackage(deps: {
  compile: () => Promise<void>;
  reloadTree: () => Promise<unknown>;
}) {
  const latest = useLatest(deps);
  return useCallback(
    async (target: ProjectFile) => {
      try {
        await request('packageAddInteractive', mainOf(target));
      } catch {
        // The log says why.
        return;
      }
      if (!inOpenProject(target)) return;
      await latest.current.reloadTree();
      await latest.current.compile();
    },
    [latest],
  );
}
