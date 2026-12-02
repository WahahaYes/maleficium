import { useCallback, useState } from 'react';
import { emit, emitFailure } from '../lib/events';
import { historyStore } from '../lib/history';
import { joinPath } from '../lib/paths';
import { projectIndex, type Query } from '../lib/project-index';
import { relInProject as relInWorkspace, workspace } from '../lib/workspace';
import { useWorkspace } from './useWorkspace';

/** Project-relative path of a file inside the open project, else null. */
const relInProject = (abs: string) => relInWorkspace(workspace.get(), abs);

// Project-wide search and replace, plus the one-step undo of the last replace.
export function useProjectReplace({ mainFile }: { mainFile: string | null }) {
  const projectId = useWorkspace((s) => s.project?.rootId ?? null);
  const root = useWorkspace((s) => s.project?.root ?? null);
  const runSearch = useCallback(
    (q: Query) => {
      if (!projectId) return Promise.reject(new Error('no project open'));
      const main = mainFile ? relInProject(mainFile) : null;
      return projectIndex().search(projectId, q, main);
    },
    [projectId, mainFile],
  );
  // The last replace, undoable in one step while it stands.
  const [lastReplace, setLastReplace] = useState<{
    batch: string;
    replacements: number;
    files: number;
  } | null>(null);
  const runPreview = useCallback(
    (q: Query, replacement: string) => {
      if (!projectId) return Promise.reject(new Error('no project open'));
      const main = mainFile ? relInProject(mainFile) : null;
      return projectIndex().replacePreview(projectId, q, replacement, main);
    },
    [projectId, mainFile],
  );
  // Open buffers take their new text in place (undoable in the editor too);
  // closed files are written by the core. One history batch covers both.
  const runApply = useCallback(
    async (token: string) => {
      if (!projectId || !root) throw new Error('no project open');
      const keepOpen = [...workspace.get().buffers.keys()]
        .map((abs) => relInProject(abs))
        .filter((r): r is string => r != null);
      try {
        const res = await projectIndex().replaceApply(projectId, token, keepOpen);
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
    const files = await historyStore().batchFiles(projectId, batch);
    let restored = 0;
    for (const f of files) {
      const abs = joinPath(root, f.rel);
      if (workspace.get().buffers.has(abs)) {
        const bytes = await historyStore().getRevision(projectId, f.rel, f.rev);
        if (!bytes) continue;
        const text = new TextDecoder().decode(bytes);
        workspace.setText(abs, text);
        restored += 1;
      } else if (await historyStore().restoreRevision(projectId, f.rel, f.rev)) {
        restored += 1;
      }
    }
    setLastReplace(null);
    if (restored === files.length && files.length > 0) {
      emit({
        scope: 'fs',
        kind: 'success',
        actor: 'user',
        message: `undid replace in ${restored} files`,
        event: { action: 'replace.undo', batch, files: restored },
      });
    } else {
      emit({
        scope: 'fs',
        kind: 'warn',
        actor: 'user',
        message: `undo replace restored ${restored} of ${files.length} files`,
        event: {
          action: 'replace.failed',
          error: `restored ${restored} of ${files.length} files of ${batch}`,
        },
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
