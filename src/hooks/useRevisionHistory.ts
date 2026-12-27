// useRevisionHistory.ts — app-local revision snapshots for project files.
//
// Snapshots are keyed by (projectId, relPath): a file outside the open
// project has no history and reads zero. Restore writes the revision back to
// disk and the store keeps the replaced state as a revision of its own, so
// the list is always the way back.

import { useCallback, useEffect, useState } from 'react';
import {
  buildRevisionRows,
  historyAvailability,
  retentionSummary,
  truncationNotice,
  type HistoryAvailability,
  type RevisionRow,
} from '../lib/history.view';
import { sendText } from '../lib/files';
import { relUnder } from '../lib/paths';
import { changeFiles, inTurn } from '../lib/saveOpen';
import { blob, request } from '../lib/service.tauri';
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
  /** Count the kept revisions of `path` again, as after a save of it. */
  const refreshRevisionCount = useCallback(
    async (path: string): Promise<void> => {
      const rel = relInProject(path);
      if (!projectId || !rel) {
        setRevisionCount(0);
        return;
      }
      setRevisionCount((await request('historyList', { rootId: projectId, rel })).revisions.length);
    },
    [projectId],
  );
  // The counter follows the active file; a file outside the project reads 0.
  const activeRel = root && fileName ? relUnder(root, fileName) : null;
  useEffect(() => {
    if (!projectId || !activeRel) return;
    let live = true;
    void request('historyList', { rootId: projectId, rel: activeRel }).then(({ revisions }) => {
      if (live) setRevisionCount(revisions.length);
    });
    return () => {
      live = false;
    };
  }, [projectId, activeRel]);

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
    const { revisions, retention } = await request('historyList', { rootId: projectId, rel });
    const rows = buildRevisionRows(revisions, Date.now());
    setHistoryRows(rows);
    setHistorySummary(retentionSummary(retention));
    setHistoryNotice(truncationNotice(rows.length, retention));
    setRevisionCount(revisions.length);
  }, [fileName, projectId, root]);

  // Restore writes the revision back to disk; the store keeps the replaced
  // state, with what was typed last, as a revision of its own, so the list is
  // the way back.
  const restoreRevision = useCallback(
    async (rev: string) => {
      const rel = fileName ? relInProject(fileName) : null;
      if (!projectId || !fileName || !rel) return;
      setRestoringRev(rev);
      try {
        const buffer = () => workspace.get().buffers.get(fileName);
        const restore = async () => {
          const sent = buffer();
          const unsaved = sent?.dirty ? { text: sent.value, base: sent.disk } : null;
          const send = () => blob('historyRestore', { rootId: projectId, rel, rev, unsaved });
          const bytes = await (unsaved ? sendText(fileName, send) : send());
          const text = new TextDecoder().decode(bytes);
          if (buffer()?.value === sent?.value) {
            workspace.reload(fileName, text);
            return 'restored ' + rel;
          }
          // Typed while the request ran: the next save keeps the revision in history.
          workspace.acknowledgeDisk(fileName, text);
          return `restored ${rel} on disk; the editor keeps what you typed since`;
        };
        workspace.setStatus(await changeFiles(() => inTurn(fileName, restore)));
      } catch (e) {
        workspace.setStatus(`${rel} not restored: ${String(e)}`);
        return;
      } finally {
        setRestoringRev(null);
      }
      await openHistory();
    },
    [fileName, openHistory, projectId],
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
