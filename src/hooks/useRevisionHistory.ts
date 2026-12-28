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
  type FileHistory,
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
  /** What the dialog lists; null when there is nothing to list. */
  const [listed, setListed] = useState<FileHistory | null>(null);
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
  // The dialog lists the file that was showing: it closes when another one does.
  useEffect(() => () => setHistoryOpen(false), [fileName]);

  const openHistory = useCallback(async () => {
    const history = fileName
      ? await request('historyList', partsOf(fileName)).catch(() => null)
      : null;
    // Another file shows by now.
    if ((workspace.get().active?.path ?? null) !== fileName) return;
    if (fileName && history) {
      const { revisions, retention } = history;
      const rows = buildRevisionRows(revisions, Date.now());
      setListed({
        file: fileName,
        rows,
        summary: retentionSummary(retention),
        notice: truncationNotice(rows.length, retention),
      });
      setRevisionCount(revisions.length);
    } else {
      setListed(null);
    }
    setHistoryOpen(true);
  }, [fileName]);

  // Restore writes a revision of `file` back to disk; the store keeps the
  // replaced state, with what was typed last, as a revision of its own, so the
  // list is the way back.
  const restoreRevision = useCallback(
    async (file: ProjectFile, rev: string) => {
      // The dialog of the project before still takes a click while it fades.
      if (!inOpenProject(file)) return;
      const rel = relOf(file);
      setRestoringRev(rev);
      try {
        const buffer = () => workspace.get().buffers.get(file);
        const restore = async () => {
          const sent = buffer();
          const unsaved = sent?.dirty ? { text: sent.value, base: sent.disk } : null;
          const send = () => blob('historyRestore', { ...partsOf(file), rev, unsaved });
          const bytes = await (unsaved ? sendText(file, send) : send());
          const text = new TextDecoder().decode(bytes);
          if (buffer()?.value === sent?.value) {
            workspace.reload(file, text);
            return 'restored ' + rel;
          }
          // Typed while the request ran: the next save keeps the revision in history.
          workspace.acknowledgeDisk(file, text);
          return `restored ${rel} on disk; the editor keeps what you typed since`;
        };
        workspace.setStatus(await changeFiles(() => inTurn(file, restore)));
        await openHistory();
      } catch (e) {
        workspace.setStatus(`${rel} not restored: ${String(e)}`);
      } finally {
        setRestoringRev(null);
      }
    },
    [openHistory],
  );

  return {
    revisionCount: fileName ? revisionCount : 0,
    historyOpen,
    setHistoryOpen,
    listed,
    restoringRev,
    refreshRevisionCount,
    openHistory,
    restoreRevision,
  };
}
