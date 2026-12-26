import { useMemo } from 'react';
import { previewOf, type PreviewDoc, type PreviewSource } from '../lib/preview-bus';
import type { Built } from './useCompile';
import { useSession } from './useSession';

/**
 * The pdf on show in the open project: of the file this window last built
 * there, until the project's main file changes, else of the main file.
 */
export function usePreviewDoc(
  projectId: string | null,
  built: Built | null,
  main: PreviewSource | null,
): PreviewDoc | null {
  const current = built?.main === main && built.source.rootId === projectId;
  const { rootId, rootPath, mainRel } = (current ? built.source : main) ?? {};
  // One object per file: a new one opens the pdf again.
  const source = useMemo(
    () =>
      rootId !== undefined && rootPath !== undefined && mainRel !== undefined
        ? { rootId, rootPath, mainRel }
        : null,
    [rootId, rootPath, mainRel],
  );
  return previewOf(
    useSession((s) => (rootId !== undefined ? s.get(rootId)?.outputs : undefined)),
    source,
  );
}
