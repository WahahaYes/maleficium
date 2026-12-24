import { useCallback, useEffect, useMemo } from 'react';
import { anchorForLine, shouldRefreshArticle } from '../lib/article';
import { emit } from '../lib/events';
import { sourceFor } from '../lib/preview-bus';
import { useArticle } from './useArticle';

// The Article tab kept in step with the project: reloads after a newer
// compile and follows the caret's section.
export function useArticleSync({
  mainFile,
  root,
  projectId,
  previewStamp,
  compiling,
  currentLine,
  sections,
}: {
  mainFile: string | null;
  root: string | null;
  projectId: string | null;
  /** The preview's stamp; a finished compile bumps it. */
  previewStamp: number | null;
  compiling: boolean;
  currentLine: number;
  /** The active buffer's outline sections. */
  sections: { line: number; title: string }[];
}) {
  const mainDoc = useMemo(
    () =>
      mainFile && root && projectId
        ? sourceFor(mainFile, [{ rootId: projectId, path: root }])
        : null,
    [mainFile, root, projectId],
  );
  // The Article tab's bytes: loaded on demand, reloaded by hand.
  const article = useArticle(projectId);
  const { src, stamp, load, anchors } = article;
  // Auto-refresh: when the article shows bytes older than the preview,
  // reload it. Never loads on its own: the first visit stays manual (see
  // shouldRefreshArticle).
  useEffect(() => {
    if (!mainDoc) return;
    if (shouldRefreshArticle(src, stamp, previewStamp, compiling, true)) {
      void load(mainDoc.rootId, mainDoc.mainRel, previewStamp ?? 0);
    }
  }, [mainDoc, previewStamp, compiling, src, stamp, load]);
  const loadNow = useCallback(() => {
    if (mainDoc) void load(mainDoc.rootId, mainDoc.mainRel, previewStamp ?? 0);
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

  return { article, mainDoc, loadNow, anchor, onSync };
}
