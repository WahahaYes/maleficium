import { useCallback, useEffect, useMemo } from 'react';
import { anchorForLine, shouldRefreshArticle } from '../lib/article';
import { emit } from '../lib/events';
import type { PreviewSource } from '../lib/preview-bus';
import { useArticle } from './useArticle';

// The Article tab kept in step with the project: reloads after a newer
// compile and follows the caret's section.
export function useArticleSync({
  mainDoc,
  projectId,
  previewStamp,
  compiling,
  currentLine,
  sections,
}: {
  /** The project's main file. */
  mainDoc: PreviewSource | null;
  projectId: string | null;
  /** The preview's stamp: each new pdf has its own. */
  previewStamp: string | null;
  compiling: boolean;
  currentLine: number;
  /** The active buffer's outline sections. */
  sections: { line: number; title: string }[];
}) {
  // The Article tab's bytes: loaded on demand, reloaded by hand.
  const article = useArticle(projectId);
  const { src, stamp, load, anchors } = article;
  // Auto-refresh: when the article is not of the pdf the preview shows,
  // reload it. Never loads on its own: the first visit stays manual (see
  // shouldRefreshArticle).
  useEffect(() => {
    if (!mainDoc) return;
    if (shouldRefreshArticle(src, stamp, previewStamp, compiling)) {
      void load(mainDoc.rootId, mainDoc.mainRel, previewStamp);
    }
  }, [mainDoc, previewStamp, compiling, src, stamp, load]);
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
  const onSync = useCallback((anchor: string) => {
    emit({
      scope: 'preview',
      kind: 'info',
      actor: 'user',
      message: `article sync → ${anchor}`,
      event: { action: 'article.sync', anchor },
    });
  }, []);

  return { article, loadNow, anchor, onSync };
}
