import { useCallback, useState } from 'react';
import { errorText } from '../lib/errorText';
import { loadTex } from '../lib/files';
import type { BufferEdit, Query } from '../lib/generated/index';
import { fileIn, partsOf, relOf, type ProjectFile } from '../lib/projectFile';
import { changeFiles, inTurn } from '../lib/saveOpen';
import { request } from '../lib/service.tauri';
import { workspace } from '../lib/workspace';
import { useWorkspace } from './useWorkspace';

/** The files of `rootId` that are open, by their paths in it. */
const openRels = (rootId: string) =>
  [...workspace.get().buffers.keys()].filter((f) => partsOf(f).rootId === rootId).map(relOf);

/** Give the open documents the new texts, which are edits like any other. */
async function takeEdits(rootId: string, edits: readonly BufferEdit[]) {
  for (const { rel, text } of edits) {
    const path = fileIn(rootId, rel);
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
  mainFile: ProjectFile | null;
  /** Gives the index the unsaved buffers as they are now. */
  syncOverlays: () => Promise<void>;
  /** Has the open documents among `paths` take what the disk holds. */
  checkExternal: (paths: readonly ProjectFile[]) => Promise<void>;
}) {
  const projectId = useWorkspace((s) => s.project?.rootId ?? null);
  const runSearch = useCallback(
    async (q: Query) => {
      if (!projectId) throw new Error('no project open');
      await syncOverlays();
      const mainRel = mainFile && relOf(mainFile);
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
      const mainRel = mainFile && relOf(mainFile);
      return request('replacePreview', { rootId: projectId, query: q, replacement, mainRel });
    },
    [projectId, mainFile, syncOverlays],
  );
  // Open buffers take their new text in place (undoable in the editor too);
  // closed files are written by the service. One history batch covers both.
  const runApply = useCallback(
    async (token: string) => {
      if (!projectId) throw new Error('no project open');
      const res = await changeFiles(async () => {
        const applied = await request('replaceApply', {
          rootId: projectId,
          token,
          keepOpen: openRels(projectId),
        });
        // The edits are paths in the project the replace ran in.
        await takeEdits(projectId, applied.edits);
        return applied;
      });
      const files = res.written.length + res.edits.length;
      setLastReplace({ batch: res.batch, replacements: res.replacements, files });
      // One opened since then may hold the text from before.
      await checkExternal(res.written.map((rel) => fileIn(projectId, rel)));
      return res;
    },
    [projectId, checkExternal],
  );
  const undoReplace = useCallback(async () => {
    if (!projectId || !lastReplace) return;
    const { batch } = lastReplace;
    let restored: number;
    let skipped: string[];
    try {
      const res = await changeFiles(async () => {
        const undone = await request('replaceUndo', {
          rootId: projectId,
          batch,
          keepOpen: openRels(projectId),
        });
        await takeEdits(projectId, undone.edits);
        return undone;
      });
      setLastReplace((last) => (last?.batch === batch ? null : last));
      await checkExternal(res.restored.map((f) => fileIn(projectId, f.rel)));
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
  }, [projectId, lastReplace, checkExternal]);
  // A replace belongs to the project it ran in.
  const [replaceProject, setReplaceProject] = useState(projectId);
  if (projectId !== replaceProject) {
    setReplaceProject(projectId);
    setLastReplace(null);
  }
  return { lastReplace, runSearch, runPreview, runApply, undoReplace };
}
