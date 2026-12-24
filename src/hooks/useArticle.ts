// useArticle.ts — the Article tab's page.
//
// Loads the reader bundle for the open main file on demand, as the URL of
// the page the app shelved (a fresh one per load). A finished compile
// auto-refreshes through the preview stamp.

import { useCallback, useState } from 'react';
import { openArticle } from '../lib/article.tauri';
import { emit } from '../lib/events';
import type { ArticleAnchor } from '../lib/generated/api';
import { workspace } from '../lib/workspace';

export function useArticle(projectId: string | null) {
  const [src, setSrc] = useState<string | null>(null);
  const [anchors, setAnchors] = useState<ArticleAnchor[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  /** The preview's stamp when the page was last loaded. */
  const [stamp, setStamp] = useState<string | null>(null);

  // Another project starts with no page.
  const [ofProject, setOfProject] = useState(projectId);
  if (projectId !== ofProject) {
    setOfProject(projectId);
    setSrc(null);
    setAnchors([]);
    setError(null);
    setStamp(null);
  }

  const load = useCallback(async (rootId: string, mainRel: string, atStamp: string | null) => {
    setStamp(atStamp);
    setLoading(true);
    setError(null);
    const left = () => rootId !== workspace.get().project?.rootId;
    try {
      const view = await openArticle({ rootId, mainRel });
      if (left()) return;
      setSrc(view.src);
      setAnchors(view.anchors);
      emit({
        scope: 'preview',
        kind: 'success',
        actor: 'user',
        message: `article loaded (${view.anchors.length} sections)`,
        event: { action: 'article.load', anchors: view.anchors.length },
      });
    } catch (e) {
      if (left()) return;
      const failure = String(e);
      setError(failure);
      emit({
        scope: 'preview',
        kind: 'error',
        actor: 'user',
        message: `article failed to load (${failure.slice(0, 120)})`,
        event: { action: 'article.load-failed', error: failure.slice(0, 200) },
      });
    } finally {
      setLoading(false);
    }
  }, []);

  return { src, anchors, loading, error, stamp, load };
}
