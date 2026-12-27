import { useCallback, useState } from 'react';
import { errorText } from '../lib/errorText';
import { loadTex } from '../lib/files';
import type { BufferEdit, Query } from '../lib/generated/index';
import { joinPath } from '../lib/paths';
import { changeFiles, inTurn } from '../lib/saveOpen';
import { request } from '../lib/service.tauri';
import { relInProject as relInWorkspace, workspace } from '../lib/workspace';
import { useWorkspace } from './useWorkspace';

/** Project-relative path of a file inside the open project, else null. */
const relInProject = (abs: string) => relInWorkspace(workspace.get(), abs);

/** The project-relative paths of the open buffers. */
const openRels = () =>
  [...workspace.get().buffers.keys()].map(relInProject).filter((r): r is string => r != null);

/** Give the open documents the new texts, which are edits like any other. */
async function takeEdits(root: string, edits: readonly BufferEdit[]) {
  for (const { rel, text } of edits) {
    const path = joinPath(root, rel);
    if (workspace.get().buffers.has(path)) {
      workspace.setText(path, text);
      continue;
    }
    // Closed since the replace began, so nothing wrote it.
    await inTurn(path, async () => {
      const onDisk = await loadTex(path).catch(() => null);
      if (onDisk === null) return;
      workspace.setText(path, text);
      workspace.acknowledgeDisk(path, onDisk);
    });
  }
}

// Project-wide search and replace, plus the one-step undo of the last replace.
export function useProjectReplace({
  mainFile,
  syncOverlays,
  checkExternal,
}: {
  mainFile: string | null;
  /** Gives the index the unsaved buffers as they are now. */
  syncOverlays: () => Promise<void>;
  /** Has the open documents among `paths` take what the disk holds. */
  checkExternal: (paths: readonly string[]) => Promise<void>;
}) {
  const projectId = useWorkspace((s) => s.project?.rootId ?? null);
  const root = useWorkspace((s) => s.project?.root ?? null);
  const runSearch = useCallback(
    async (q: Query) => {
      if (!projectId) throw new Error('no project open');
      await syncOverlays();
      const mainRel = mainFile ? relInProject(mainFile) : null;
      return request('searchText', { rootId: projectId, query: q, mainRel, max: 1000 });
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
      const mainRel = mainFile ? relInProject(mainFile) : null;
      return request('replacePreview', { rootId: projectId, query: q, replacement, mainRel });
    },
    [projectId, mainFile, syncOverlays],
  );
  // Open buffers take their new text in place (undoable in the editor too);
  // closed files are written by the service. One history batch covers both.
  const runApply = useCallback(
    async (token: string) => {
      if (!projectId || !root) throw new Error('no project open');
      const res = await changeFiles(async () => {
        const applied = await request('replaceApply', {
          rootId: projectId,
          token,
          keepOpen: openRels(),
        });
        // The edits are paths in the project the replace ran in.
        await takeEdits(root, applied.edits);
        return applied;
      });
      const files = res.written.length + res.edits.length;
      setLastReplace({ batch: res.batch, replacements: res.replacements, files });
      // One opened since then may hold the text from before.
      await checkExternal(res.written.map((rel) => joinPath(root, rel)));
      return res;
    },
    [projectId, root, checkExternal],
  );
  const undoReplace = useCallback(async () => {
    if (!projectId || !root || !lastReplace) return;
    const { batch } = lastReplace;
    let restored: number;
    let skipped: string[];
    try {
      const res = await changeFiles(async () => {
        const undone = await request('replaceUndo', {
          rootId: projectId,
          batch,
          keepOpen: openRels(),
        });
        await takeEdits(root, undone.edits);
        return undone;
      });
      setLastReplace((last) => (last?.batch === batch ? null : last));
      await checkExternal(res.restored.map((f) => joinPath(root, f.rel)));
      restored = res.restored.length + res.edits.length;
      skipped = res.skipped.map((s) => `${s.rel} (${s.reason})`);
    } catch (e) {
      workspace.setStatus('undo replace failed: ' + errorText(e, 120));
      return;
    }
    workspace.setStatus(
      skipped.length === 0
        ? `undid replace in ${restored} files. Any later edits you had saved in them are in File History`
        : `undo replace restored ${restored} files, not ${skipped.join(', ')}. Any later edits you had saved in the restored files are in File History`,
    );
  }, [projectId, root, lastReplace, checkExternal]);
  // A replace belongs to the project it ran in.
  const [replaceProject, setReplaceProject] = useState(projectId);
  if (projectId !== replaceProject) {
    setReplaceProject(projectId);
    setLastReplace(null);
  }
  return { lastReplace, runSearch, runPreview, runApply, undoReplace };
}
