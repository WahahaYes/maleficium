// useRevisionHistory.ts — app-local revision snapshots for project files.
//
// Snapshots are kept per file of a project. Restore writes the revision back to
// disk and the store keeps the replaced state as a revision of its own, so
// the list is always the way back.

import { useCallback, useEffect, useState } from 'react';
import {
  buildRevisionRows,
  retentionSummary,
  truncationNotice,
  type HistoryAvailability,
  type RevisionRow,
} from '../lib/history.view';
import { sendText } from '../lib/files';
import { partsOf, relOf, type ProjectFile } from '../lib/projectFile';
import { changeFiles, inTurn } from '../lib/saveOpen';
import { blob, request } from '../lib/service.tauri';
import { inOpenProject, workspace } from '../lib/workspace';
import { useWorkspace } from './useWorkspace';

export function useRevisionHistory() {
  const fileName = useWorkspace((s) => s.active?.path ?? null);

  const [revisionCount, setRevisionCount] = useState(0);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [historyRows, setHistoryRows] = useState<RevisionRow[]>([]);
  const [historyAvail, setHistoryAvail] = useState<HistoryAvailability>('unavailable');
  const [historySummary, setHistorySummary] = useState<string | null>(null);
  const [historyNotice, setHistoryNotice] = useState<string | null>(null);
  const [restoringRev, setRestoringRev] = useState<string | null>(null);
  /** Count the kept revisions of `path` again, as after a save of it. */
  const refreshRevisionCount = useCallback(async (path: ProjectFile): Promise<void> => {
    // A call that names a closed project opens it again.
    if (!inOpenProject(path)) return;
    setRevisionCount((await request('historyList', partsOf(path))).revisions.length);
  }, []);
  // The counter follows the active file.
  useEffect(() => {
    if (!fileName) return;
    let live = true;
    void request('historyList', partsOf(fileName)).then(({ revisions }) => {
      if (live) setRevisionCount(revisions.length);
    });
    return () => {
      live = false;
    };
  }, [fileName]);

  const openHistory = useCallback(async () => {
    setHistoryAvail(fileName ? 'ready' : 'unavailable');
    setHistoryOpen(true);
    if (!fileName) {
      setHistoryRows([]);
      setHistorySummary(null);
      setHistoryNotice(null);
      return;
    }
    const { revisions, retention } = await request('historyList', partsOf(fileName));
    const rows = buildRevisionRows(revisions, Date.now());
    setHistoryRows(rows);
    setHistorySummary(retentionSummary(retention));
    setHistoryNotice(truncationNotice(rows.length, retention));
    setRevisionCount(revisions.length);
  }, [fileName]);

  // Restore writes the revision back to disk; the store keeps the replaced
  // state, with what was typed last, as a revision of its own, so the list is
  // the way back.
  const restoreRevision = useCallback(
    async (rev: string) => {
      if (!fileName) return;
      const rel = relOf(fileName);
      setRestoringRev(rev);
      try {
        const buffer = () => workspace.get().buffers.get(fileName);
        const restore = async () => {
          const sent = buffer();
          const unsaved = sent?.dirty ? { text: sent.value, base: sent.disk } : null;
          const send = () => blob('historyRestore', { ...partsOf(fileName), rev, unsaved });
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
    [fileName, openHistory],
  );

  return {
    revisionCount: fileName ? revisionCount : 0,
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
