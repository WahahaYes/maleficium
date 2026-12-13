// useRevisionHistory.ts — app-local revision snapshots for project files.
//
// Snapshots are keyed by (projectId, relPath): a file outside the open
// project has no history and reads zero. Restore writes the revision back to
// disk and the store keeps the replaced state as a revision of its own, so
// the list is always the way back.

import { useCallback, useEffect, useState } from 'react';
import { emit } from '../lib/events';
import { revisionRecordData, revisionRestoreData } from '../lib/eventlog';
import { historyStore, type RecordOutcome } from '../lib/history';
import {
  buildRevisionRows,
  historyAvailability,
  retentionSummary,
  truncationNotice,
  type HistoryAvailability,
  type RevisionRow,
} from '../lib/history.view';
import { relUnder } from '../lib/paths';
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
  const refreshRevisionCount = useCallback(
    async (path: string): Promise<number> => {
      const rel = relInProject(path);
      if (!projectId || !rel) {
        setRevisionCount(0);
        return 0;
      }
      const n = (await history.listRevisions(projectId, rel)).length;
      setRevisionCount(n);
      return n;
    },
    [history, projectId],
  );
  /** Note a core-recorded save: refresh the count and log the revision event. */
  const noteSavedRevision = useCallback(
    async (path: string, outcome: RecordOutcome) => {
      const rel = relInProject(path);
      const revisions = await refreshRevisionCount(path);
      if (!rel) return;
      emit({
        scope: 'fs',
        kind: 'info',
        actor: 'system',
        message: outcome.stored
          ? `revision ${outcome.rev} of ${rel} (${revisions} kept)`
          : `no revision for ${rel} (${outcome.reason})`,
        event: revisionRecordData(rel, outcome, revisions),
      });
    },
    [refreshRevisionCount],
  );
  // The counter follows the active file; a file outside the project reads 0.
  const activeRel = root && fileName ? relUnder(root, fileName) : null;
  useEffect(() => {
    if (!projectId || !activeRel) return;
    let live = true;
    void history.listRevisions(projectId, activeRel).then((revs) => {
      if (live) setRevisionCount(revs.length);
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
    const [revs, info] = await Promise.all([
      history.listRevisions(projectId, rel),
      history.retentionInfo(projectId),
    ]);
    const rows = buildRevisionRows(revs, Date.now());
    setHistoryRows(rows);
    setHistorySummary(retentionSummary(info));
    setHistoryNotice(truncationNotice(rows.length, info));
    setRevisionCount(revs.length);
  }, [fileName, history, projectId, root]);

  // Restore writes the revision back to disk; the store keeps the replaced
  // state as a revision of its own, so the list is the way back.
  const restoreRevision = useCallback(
    async (rev: string) => {
      const rel = fileName ? relInProject(fileName) : null;
      if (!projectId || !fileName || !rel) return;
      setRestoringRev(rev);
      try {
        const bytes = await history.restoreRevision(projectId, rel, rev);
        if (!bytes) {
          workspace.setStatus('restore unavailable');
          emit({
            scope: 'fs',
            kind: 'warn',
            actor: 'user',
            message: 'restore unavailable for ' + rel,
            event: { action: 'revision.restore-unavailable', rel, rev },
          });
          return;
        }
        const text = new TextDecoder().decode(bytes);
        workspace.reload(fileName, text);
        workspace.setStatus('restored ' + rel);
        emit({
          scope: 'fs',
          kind: 'success',
          actor: 'user',
          message: 'restored ' + rel,
          event: revisionRestoreData(rel, rev, text.length),
        });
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
    noteSavedRevision,
    openHistory,
    restoreRevision,
  };
}
