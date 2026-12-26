// useRevisionHistory.ts — app-local revision snapshots for project files.
//
// Snapshots are keyed by (projectId, relPath): a file outside the open
// project has no history and reads zero. Restore writes the revision back to
// disk and the store keeps the replaced state as a revision of its own, so
// the list is always the way back.

import { useCallback, useEffect, useState } from 'react';
import { errorText } from '../lib/errorText';
import { historyStore } from '../lib/history';
import {
  buildRevisionRows,
  historyAvailability,
  retentionSummary,
  truncationNotice,
  type HistoryAvailability,
  type RevisionRow,
} from '../lib/history.view';
import { relUnder } from '../lib/paths';
import { changeFiles, onceSaved } from '../lib/saveOpen';
import { relInProject as relInWorkspace, workspace } from '../lib/workspace';
import { useWorkspace } from './useWorkspace';

/** Project-relative path of a file inside the open project, else null. */
const relInProject = (abs: string) => relInWorkspace(workspace.get(), abs);

export function useRevisionHistory() {
  const root = useWorkspace((s) => s.project?.root ?? null);
  const projectId = useWorkspace((s) => s.project?.rootId ?? null);
  const fileName = useWorkspace((s) => s.active?.path ?? null);

  const [revisionCount, setRevisionCount] = useState(0);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [historyRows, setHistoryRows] = useState<RevisionRow[]>([]);
  const [historyAvail, setHistoryAvail] = useState<HistoryAvailability>('unavailable');
  const [historySummary, setHistorySummary] = useState<string | null>(null);
  const [historyNotice, setHistoryNotice] = useState<string | null>(null);
  const [restoringRev, setRestoringRev] = useState<string | null>(null);
  const history = historyStore();
  /** Count the kept revisions of `path` again, as after a save of it. */
  const refreshRevisionCount = useCallback(
    async (path: string): Promise<void> => {
      const rel = relInProject(path);
      if (!projectId || !rel) {
        setRevisionCount(0);
        return;
      }
      setRevisionCount((await history.list(projectId, rel)).revisions.length);
    },
    [history, projectId],
  );
  // The counter follows the active file; a file outside the project reads 0.
  const activeRel = root && fileName ? relUnder(root, fileName) : null;
  useEffect(() => {
    if (!projectId || !activeRel) return;
    let live = true;
    void history.list(projectId, activeRel).then(({ revisions }) => {
      if (live) setRevisionCount(revisions.length);
    });
    return () => {
      live = false;
    };
  }, [history, projectId, activeRel]);

  const openHistory = useCallback(async () => {
    const rel = fileName ? relInProject(fileName) : null;
    const avail = historyAvailability({
      hasProject: root != null,
      relPath: rel,
      storeReady: projectId != null,
    });
    setHistoryAvail(avail);
    setHistoryOpen(true);
    if (avail !== 'ready' || !projectId || !rel) {
      setHistoryRows([]);
      setHistorySummary(null);
      setHistoryNotice(null);
      return;
    }
    const { revisions, retention } = await history.list(projectId, rel);
    const rows = buildRevisionRows(revisions, Date.now());
    setHistoryRows(rows);
    setHistorySummary(retentionSummary(retention));
    setHistoryNotice(truncationNotice(rows.length, retention));
    setRevisionCount(revisions.length);
  }, [fileName, history, projectId, root]);

  // Restore writes the revision back to disk; the store keeps the replaced
  // state, with what was typed last, as a revision of its own, so the list is
  // the way back.
  const restoreRevision = useCallback(
    async (rev: string) => {
      const rel = fileName ? relInProject(fileName) : null;
      if (!projectId || !fileName || !rel) return;
      setRestoringRev(rev);
      try {
        const restore = async () => {
          const bytes = await history.restoreRevision(projectId, rel, rev);
          workspace.reload(fileName, new TextDecoder().decode(bytes));
        };
        await changeFiles(() => onceSaved(fileName, restore));
        workspace.setStatus('restored ' + rel);
      } catch (e) {
        workspace.setStatus(`${rel} not restored: ${errorText(e)}`);
        return;
      } finally {
        setRestoringRev(null);
      }
      await openHistory();
    },
    [fileName, history, openHistory, projectId],
  );

  return {
    revisionCount: projectId && activeRel ? revisionCount : 0,
    historyOpen,
    setHistoryOpen,
    historyRows,
    historyAvail,
    historySummary,
    historyNotice,
    setHistoryNotice,
    restoringRev,
    refreshRevisionCount,
    openHistory,
    restoreRevision,
  };
}
