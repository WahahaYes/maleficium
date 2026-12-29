// useArticle.ts — the Article tab's page.
//
// Loads the page the app keeps of the main file's last compile, once it is
// made, as the URL the app shelved it under (a fresh one per load).

import { useCallback, useRef, useState } from 'react';
import { openArticle } from '../lib/article.tauri';
import type { ArticleAnchor } from '../lib/generated/api';
import { mainOf, type ProjectFile } from '../lib/projectFile';
import { needsTexFiles } from '../lib/texFiles';
import { workspace } from '../lib/workspace';

export function useArticle(projectId: string | null) {
  const [src, setSrc] = useState<string | null>(null);
  const [anchors, setAnchors] = useState<ArticleAnchor[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  /** The pdf's stamp when a load last began, whatever came of it. */
  const [stamp, setStamp] = useState<string | null>(null);

  // Another project starts with no page.
  const [ofProject, setOfProject] = useState(projectId);
  if (projectId !== ofProject) {
    setOfProject(projectId);
    setSrc(null);
    setAnchors([]);
    setLoading(false);
    setError(null);
    setStamp(null);
  }

  /** The load begun last: what comes of an earlier one is dropped. */
  const latest = useRef(0);
  const load = useCallback(async (main: ProjectFile, atStamp: string | null) => {
    const { rootId } = mainOf(main);
    setStamp(atStamp);
    setLoading(true);
    setError(null);
    const own = ++latest.current;
    const left = () => own !== latest.current || rootId !== workspace.get().project?.rootId;
    try {
      const missing = await needsTexFiles();
      if (left()) return;
      if (missing) {
        setError(missing);
        return;
      }
      const view = await openArticle(mainOf(main));
      if (left()) return;
      setSrc(view.src);
      setAnchors(view.anchors);
    } catch (e) {
      if (left()) return;
      const failure = String(e);
      setError(failure);
    } finally {
      if (!left()) setLoading(false);
    }
  }, []);

  return { src, anchors, loading, error, stamp, load };
}
