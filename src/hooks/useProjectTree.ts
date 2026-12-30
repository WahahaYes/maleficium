// useProjectTree.ts — opening a project, and the recent ones.
//
// Opening is grant-first: the backend validates and registers the root
// before the tree is touched, so an unreachable root fails first.

import { useEffect, useRef, useState } from 'react';
import { pickDirectory } from '../lib/dialogs.tauri';
import { openFile, refreshTree } from '../lib/files';
import { closeProjectRoot, openProjectRoot } from '../lib/projectAccess';
import {
  getRecentProjects,
  launchTarget,
  pruneRecentProjects,
  touchRecentProject,
} from '../lib/recentProjects';
import { fileIn } from '../lib/projectFile';
import { request } from '../lib/service.tauri';
import { tell } from '../lib/tell';
import { workspace } from '../lib/workspace';
import { closeAll } from './useBufferManager';

export function useProjectTree({
  compileOpened,
  syncOverlays,
}: {
  /** Compile the main file of the project that was just opened. */
  compileOpened: () => Promise<void>;
  /** Give the index the unsaved text; `afresh` when it has none of this window's. */
  syncOverlays: (afresh?: boolean) => Promise<void>;
}) {
  // Recents for File > Open Recent as state. Restored entries re-validate
  // via stat.
  const [recentProjects, setRecentProjects] = useState<string[]>(() => getRecentProjects());
  /** The opens asked for so far, and the newest of them that was granted. */
  const asked = useRef(0);
  const newest = useRef(0);
  /** Whether a project asked for after `turn` was granted: the open of that turn stops. */
  const late = (turn: number) => turn < newest.current;
  /** Open project `r`: the previous project's files close, the main file
   *  opens and compiles.
   *  `turn` is when it was asked for: now, unless something came before it. */
  async function openRoot(r: string, turn = ++asked.current) {
    // The backend grant comes first: validation fails closed on invalid
    // roots (empty/NUL/relative/missing/non-dir), and the grant binds the
    // root for the service. A failed grant leaves the current
    // project untouched.
    const grant = await openProjectRoot(r);
    if (!grant.ok || !grant.path || !grant.rootId) {
      const reason = (grant.error ?? 'grant failed').slice(0, 200);
      if (!late(turn)) tell(`Could not open ${r}: ${reason}`);
      return;
    }
    newest.current = Math.max(newest.current, turn);
    // The previous project's files close first (unsaved text is saved);
    // one that cannot be saved stays open and the switch is called off.
    const unsaved = late(turn) ? null : await closeAll();
    if (unsaved !== null || late(turn)) {
      // Opening it dropped this window's unsaved text there, and it may be
      // the project that stays open.
      await closeProjectRoot(grant.rootId);
      await syncOverlays(true);
      return;
    }
    const canon = grant.path;
    const previous = workspace.get().project;
    workspace.setProject({
      root: canon,
      rootId: grant.rootId,
    });
    // The previous project closes once no unsaved text is on its way there:
    // one that landed later would open it again.
    if (previous) void syncOverlays().then(() => closeProjectRoot(previous.rootId));
    setRecentProjects(touchRecentProject(canon));
    await refreshTree();
    const mainRel = grant.main?.rel;
    const m = mainRel ? fileIn(grant.rootId, mainRel) : null;
    // Open the main file on project select. No main → no document open:
    // the editor shows its empty pane.
    if (m) await openFile(m);
    if (late(turn)) return;
    // Compile on open, once the editor is populated, so the preview and
    // the article are current. Open never fails because the compile did.
    if (m) void compileOpened();
  }

  async function open() {
    const r = await pickDirectory();
    if (r) await openRoot(r);
  }

  /** Open the welcome tour (written into app data the first time). */
  async function openWelcome(turn = ++asked.current) {
    try {
      const { path } = await request('templateCreate', {
        template: 'welcome',
        parent: null,
        name: null,
      });
      await openRoot(path, turn);
    } catch {
      // The log says why.
    }
  }

  // Restore-on-launch: the most recent project that still resolves, else
  // the welcome tour. Runs
  // once, and gives way to a project the user opened meanwhile; recents are
  // pruned only when every one fails validation.
  const restoredRef = useRef(false);
  useEffect(() => {
    if (restoredRef.current) return;
    restoredRef.current = true;
    const turn = ++asked.current;
    void (async () => {
      const recents = getRecentProjects();
      const target = await launchTarget(recents, async (r) => {
        // Moved, deleted, or no longer grantable roots are stale.
        const grant = await openProjectRoot(r);
        if (grant.rootId) await closeProjectRoot(grant.rootId);
        return grant.path;
      });
      if (late(turn)) return;
      if (target !== 'welcome') {
        await openRoot(target.open, turn);
        return;
      }
      if (recents.length > 0) {
        setRecentProjects(pruneRecentProjects((kept) => !recents.includes(kept)));
      }
      await openWelcome(turn);
    })();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  return {
    recents: recentProjects,
    clearRecents: () => setRecentProjects(pruneRecentProjects(() => false)),
    openRoot,
    open,
    openWelcome,
  };
}
