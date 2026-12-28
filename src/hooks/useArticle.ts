// useArticle.ts — the Article tab's page.
//
// Loads the reader bundle for the open main file on demand, as the URL of
// the page the app shelved (a fresh one per load).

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
  /** The end of each project's last build: two at once would share their files. */
  const builds = useRef(new Map<string, Promise<void>>());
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
      await builds.current.get(rootId);
      if (left()) return;
      const build = openArticle(mainOf(main));
      const ended = () => {};
      builds.current.set(rootId, build.then(ended, ended));
      const view = await build;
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
