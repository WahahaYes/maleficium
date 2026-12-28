import { useCallback, useMemo } from 'react';
import { anchorForLine } from '../lib/article';
import type { ProjectFile } from '../lib/projectFile';
import { useArticle } from './useArticle';
import { usePreviewDoc } from './usePreviewDoc';

// The Article tab's page for the project's main file, and the caret's section
// in it.
export function useArticleSync({
  mainFile,
  projectId,
  currentLine,
  sections,
}: {
  /** The project's main file. */
  mainFile: ProjectFile | null;
  projectId: string | null;
  currentLine: number;
  /** The active buffer's outline sections. */
  sections: { line: number; title: string }[];
}) {
  const article = useArticle(projectId);
  const { load, anchors } = article;
  const stamp = usePreviewDoc(mainFile)?.stamp ?? null;
  const loadNow = useCallback(() => {
    if (mainFile) void load(mainFile, stamp);
  }, [mainFile, load, stamp]);

  // Forward-only sync: the caret line's section maps to the article anchor
  // the frame scrolls to. The article names the same headings the outline
  // does, with latexml numbers attached.
  const anchor = useMemo(
    () => anchorForLine(currentLine, sections, anchors),
    [currentLine, sections, anchors],
  );
  return { article, stamp, loadNow, anchor };
}
