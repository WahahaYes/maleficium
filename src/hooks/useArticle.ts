// useArticle.ts — the Article tab's page.
//
// Loads the page the app keeps of the project's main file's last compile, once
// it is made, as the URL the app shelved it under (a fresh one per load).

import { useCallback, useRef, useState } from 'react';
import { openArticle } from '../lib/article.tauri';
import { mainOf, type ProjectFile } from '../lib/projectFile';
import { needsTexFiles } from '../lib/texFiles';
import { workspace } from '../lib/workspace';
import { usePreviewDoc } from './usePreviewDoc';

export function useArticle(mainFile: ProjectFile | null, projectId: string | null) {
  const [src, setSrc] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  /** The pdf's stamp when a load last began, whatever came of it. */
  const [triedStamp, setTriedStamp] = useState<string | null>(null);

  // Another project starts with no page.
  const [ofProject, setOfProject] = useState(projectId);
  if (projectId !== ofProject) {
    setOfProject(projectId);
    setSrc(null);
    setLoading(false);
    setError(null);
    setTriedStamp(null);
  }

  /** The load begun last: what comes of an earlier one is dropped. */
  const latest = useRef(0);
  /** Which writing of the main file's pdf there is; null with none to read. */
  const stamp = usePreviewDoc(mainFile)?.stamp ?? null;
  const onLoad = useCallback(async () => {
    if (!mainFile) return;
    const main = mainOf(mainFile);
    const { rootId } = main;
    setTriedStamp(stamp);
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
      const page = await openArticle(main);
      if (left()) return;
      setSrc(page);
    } catch (e) {
      if (left()) return;
      const failure = String(e);
      setError(failure);
    } finally {
      if (!left()) setLoading(false);
    }
  }, [mainFile, stamp]);

  return { src, loading, error, triedStamp, stamp, onLoad };
}
