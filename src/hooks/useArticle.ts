// useArticle.ts — the Article tab's page.
//
// Loads the reader bundle for the open main file on demand, as the URL of
// the page the core shelved (a fresh one per load). A finished compile
// auto-refreshes through the preview stamp.

import { useCallback, useState } from 'react';
import { articleSrc } from '../lib/article.tauri';
import { request } from '../lib/core-request.tauri';
import { emit } from '../lib/events';
import type { ArticleAnchor } from '../lib/generated/api';

export function useArticle() {
  const [src, setSrc] = useState<string | null>(null);
  const [anchors, setAnchors] = useState<ArticleAnchor[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  /** The preview stamp the shown page was exported from (0: never loaded). */
  const [stamp, setStamp] = useState(0);

  const load = useCallback(async (rootId: string, mainRel: string, atStamp = 0) => {
    setStamp(atStamp);
    setLoading(true);
    setError(null);
    try {
      const view = await request('articleBuild', { rootId, mainRel });
      setSrc(articleSrc(view.token));
      setAnchors(view.anchors);
      emit({
        scope: 'preview',
        kind: 'success',
        actor: 'user',
        message: `article loaded (${view.anchors.length} sections)`,
        event: { action: 'article.load', anchors: view.anchors.length },
      });
    } catch (e) {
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
