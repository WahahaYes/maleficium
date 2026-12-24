import { useCallback, useState } from 'react';
import { emit, emitFailure } from '../lib/events';
import { joinPath } from '../lib/paths';
import { projectIndex, type Query } from '../lib/project-index';
import { relInProject as relInWorkspace, workspace } from '../lib/workspace';
import { useWorkspace } from './useWorkspace';

/** Project-relative path of a file inside the open project, else null. */
const relInProject = (abs: string) => relInWorkspace(workspace.get(), abs);

/** The project-relative paths of the open buffers. */
const openRels = () =>
  [...workspace.get().buffers.keys()].map(relInProject).filter((r): r is string => r != null);

// Project-wide search and replace, plus the one-step undo of the last replace.
export function useProjectReplace({
  mainFile,
  syncOverlays,
}: {
  mainFile: string | null;
  /** Gives the index the unsaved buffers as they are now. */
  syncOverlays: () => Promise<void>;
}) {
  const projectId = useWorkspace((s) => s.project?.rootId ?? null);
  const root = useWorkspace((s) => s.project?.root ?? null);
  const runSearch = useCallback(
    async (q: Query) => {
      if (!projectId) throw new Error('no project open');
      await syncOverlays();
      const main = mainFile ? relInProject(mainFile) : null;
      return projectIndex().search(projectId, q, main);
    },
    [projectId, mainFile, syncOverlays],
  );
  // The last replace, undoable in one step while it stands.
  const [lastReplace, setLastReplace] = useState<{
    batch: string;
    replacements: number;
    files: number;
  } | null>(null);
  const runPreview = useCallback(
    async (q: Query, replacement: string) => {
      if (!projectId) throw new Error('no project open');
      await syncOverlays();
      const main = mainFile ? relInProject(mainFile) : null;
      return projectIndex().replacePreview(projectId, q, replacement, main);
    },
    [projectId, mainFile, syncOverlays],
  );
  // Open buffers take their new text in place (undoable in the editor too);
  // closed files are written by the service. One history batch covers both.
  const runApply = useCallback(
    async (token: string) => {
      if (!projectId || !root) throw new Error('no project open');
      try {
        const res = await projectIndex().replaceApply(projectId, token, openRels());
        // The edits are paths in the project the replace ran in.
        for (const e of res.edits) workspace.setText(joinPath(root, e.rel), e.text);
        const files = res.written.length + res.edits.length;
        setLastReplace({ batch: res.batch, replacements: res.replacements, files });
        emit({
          scope: 'fs',
          kind: 'success',
          actor: 'user',
          message: `replaced ${res.replacements} in ${files} files`,
          event: {
            action: 'replace.apply',
            files,
            replacements: res.replacements,
            batch: res.batch,
          },
        });
        return res;
      } catch (e) {
        emitFailure('fs', 'user', 'replace refused', e, { action: 'replace.failed' }, 'warn');
        throw e;
      }
    },
    [projectId, root],
  );
  const undoReplace = useCallback(async () => {
    if (!projectId || !root || !lastReplace) return;
    const { batch } = lastReplace;
    let restored: number;
    let skipped: string[];
    try {
      const res = await projectIndex().replaceUndo(projectId, batch, openRels());
      setLastReplace((last) => (last?.batch === batch ? null : last));
      for (const e of res.edits) workspace.setText(joinPath(root, e.rel), e.text);
      restored = res.restored.length + res.edits.length;
      skipped = res.skipped.map((s) => `${s.rel} (${s.reason})`);
    } catch (e) {
      emitFailure('fs', 'user', 'undo replace failed', e, { action: 'replace.failed' }, 'warn');
      return;
    }
    if (skipped.length === 0) {
      emit({
        scope: 'fs',
        kind: 'success',
        actor: 'user',
        message: `undid replace in ${restored} files. Any later edits you had saved in them are in File History`,
        event: { action: 'replace.undo', batch, files: restored },
      });
    } else {
      emit({
        scope: 'fs',
        kind: 'warn',
        actor: 'user',
        message: `undo replace restored ${restored} files, not ${skipped.join(', ')}. Any later edits you had saved in the restored files are in File History`,
        event: { action: 'replace.failed', error: `${batch} left ${skipped.join(', ')}` },
      });
    }
  }, [projectId, root, lastReplace]);
  // A replace belongs to the project it ran in.
  const [replaceProject, setReplaceProject] = useState(projectId);
  if (projectId !== replaceProject) {
    setReplaceProject(projectId);
    setLastReplace(null);
  }
  return { lastReplace, runSearch, runPreview, runApply, undoReplace };
}
