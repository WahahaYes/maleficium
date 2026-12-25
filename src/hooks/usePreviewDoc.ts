import { useMemo } from 'react';
import { previewOf, type PreviewDoc, type PreviewSource } from '../lib/preview-bus';
import { useSession } from './useSession';

/**
 * The pdf on show in the open project: of the main file this window last
 * built there (`built`), else of the project's own (`main`).
 */
export function usePreviewDoc(
  projectId: string | null,
  built: PreviewSource | null,
  main: PreviewSource | null,
): PreviewDoc | null {
  const { rootId, rootPath, mainRel } = (built?.rootId === projectId ? built : main) ?? {};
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
