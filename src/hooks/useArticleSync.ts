import { useCallback, useMemo } from 'react';
import { anchorForLine } from '../lib/article';
import type { PreviewSource } from '../lib/preview-bus';
import { useArticle } from './useArticle';

// The Article tab's page for the project's main file, and the caret's section
// in it.
export function useArticleSync({
  mainDoc,
  projectId,
  previewStamp,
  currentLine,
  sections,
}: {
  /** The project's main file. */
  mainDoc: PreviewSource | null;
  projectId: string | null;
  /** The preview's stamp: each new pdf has its own. */
  previewStamp: string | null;
  currentLine: number;
  /** The active buffer's outline sections. */
  sections: { line: number; title: string }[];
}) {
  const article = useArticle(projectId);
  const { load, anchors } = article;
  const loadNow = useCallback(() => {
    if (mainDoc) void load(mainDoc.rootId, mainDoc.mainRel, previewStamp);
  }, [mainDoc, load, previewStamp]);

  // Forward-only sync: the caret line's section maps to the article anchor
  // the frame scrolls to. The article names the same headings the outline
  // does, with latexml numbers attached.
  const anchor = useMemo(
    () => anchorForLine(currentLine, sections, anchors),
    [currentLine, sections, anchors],
  );
  return { article, loadNow, anchor };
}
