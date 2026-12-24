// useProjectTree.ts — the open project: its file tree, watcher, and recents.
//
// Opening is grant-first: the backend validates and registers the root
// before the tree is touched, so an unreachable root fails first. The service
// watches the files while the project is open, and its session events say
// what others changed.

import { useCallback, useEffect, useRef, useState } from 'react';
import { errorText } from '../lib/errorText';
import { emit } from '../lib/events';
import { listDir1Level, listTreeDeep, openProject, type TreeEntry } from '../lib/files';
import { closeProjectRoot, openProjectRoot, projectWatch } from '../lib/projectAccess';
import {
  getRecentProjects,
  launchTarget,
  pruneRecentProjects,
  touchRecentProject,
} from '../lib/recentProjects';
import type { FileHistory } from '../lib/file-history';
import type { SessionRoot } from '../lib/preview-bus';
import { welcomeProject } from '../lib/templates';
import { setMainFile } from '../lib/mainFile.tauri';
import { joinPath } from '../lib/paths';
import { touched } from '../lib/externalChange';
import type { Watch } from '../lib/generated/api';
import { workspace } from '../lib/workspace';
import { changesSeen, hearsSession, useSession } from './useSession';
import { useWorkspace } from './useWorkspace';

export interface UseProjectTreeDeps {
  setTree: (v: TreeEntry[]) => void;
  /** Re-check open buffers whose files changed on disk. */
  checkExternal: (paths: readonly string[]) => Promise<void>;
  trash: FileHistory;
  resolveMain: (r: string, rootId: string, opened: string | null) => Promise<string | null>;
  clearMainFile: () => void;
  handleSelect: (path: string) => Promise<void>;
  warmCompile: (mainAbsPath: string, project: SessionRoot, cold?: boolean) => Promise<void>;
  /** Close every open file (saving the dirty one); false when one stays open. */
  closeAll: () => Promise<boolean>;
  /** Give the index the unsaved text; `afresh` when it has none of this window's. */
  syncOverlays: (afresh?: boolean) => Promise<void>;
}

/** Whether this window hears of changes to the files in `root`; logs why the session does not. */
function isWatched(root: string, watch: Watch | null): boolean {
  if (watch?.state === 'unavailable') {
    emit({
      scope: 'fs',
      kind: 'warn',
      actor: 'system',
      message: 'live file tracking unavailable: only open files are checked for outside changes',
      event: { action: 'fs.watch-unavailable', root, error: watch.reason },
    });
  }
  return watch?.state === 'watching' && hearsSession();
}

export function useProjectTree(deps: UseProjectTreeDeps) {
  const {
    setTree,
    checkExternal,
    trash,
    resolveMain,
    clearMainFile,
    handleSelect,
    warmCompile,
    closeAll,
    syncOverlays,
  } = deps;
  const root = useWorkspace((s) => s.project?.root ?? null);
  const projectId = useWorkspace((s) => s.project?.rootId ?? null);

  const reloadTree = useCallback(
    async (r: string, deep = false) => {
      const t0 = performance.now();
      let t: TreeEntry[];
      try {
        t = deep ? await listTreeDeep(r) : await listDir1Level(r);
      } catch (e) {
        setTree([]);
        emit({
          scope: 'fs',
          kind: 'error',
          actor: 'system',
          message: 'could not list ' + r,
          event: { action: 'tree.load-failed', dir: r, error: errorText(e) },
        });
        return;
      }
      setTree(t);
      const dt = Math.round(performance.now() - t0);
      emit({
        scope: 'fs',
        kind: 'info',
        actor: 'system',
        message: `tree ${deep ? 'full' : 'root'} loaded ${t.length} rows in ${dt}ms`,
        event: { action: 'tree.load', rows: t.length, ms: dt, deep },
      });
    },
    [setTree],
  );

  // What others changed on disk (the window's own writes are left out): the
  // tree refreshes and the open buffers it touches re-check their files. When
  // changes were missed, all of them do, and the watch may be over.
  const changed = useSession((s) => (projectId ? s.get(projectId)?.changed : undefined));
  const missed = useSession((s) => (projectId ? s.get(projectId)?.missed : undefined));
  useEffect(() => {
    if (!root || !projectId || !(changed?.size || missed)) return;
    changesSeen(projectId);
    const batch = [...(changed ?? [])].map(([rel, change]) => ({
      path: joinPath(root, rel),
      change,
    }));
    const open = [...workspace.get().buffers.keys()];
    void reloadTree(root);
    const paths = batch.map((c) => c.path);
    void checkExternal(missed ? open : touched(open, paths));
    if (missed) {
      void projectWatch(projectId).then((watch) => {
        const { project } = workspace.get();
        if (project?.rootId !== projectId) return;
        const watched = isWatched(root, watch);
        if (watched !== project.watched) workspace.setProject({ ...project, watched });
      });
    }
    for (const { path, change } of batch) {
      emit({
        scope: 'fs',
        kind: 'info',
        actor: 'system',
        message: `external ${change} ${path}`,
        event: { action: 'fs.external', change, path },
      });
    }
  }, [root, projectId, changed, missed, reloadTree, checkExternal]);

  // Recents for File > Open Recent as state. Restored entries re-validate
  // via stat.
  const [recentProjects, setRecentProjects] = useState<string[]>(() => getRecentProjects());
  /** Open project `r`: the previous project's files close, the main file
   *  opens and compiles (with `compile: false`, only from a usable cache). */
  async function openRoot(r: string, opts?: { compile?: boolean; main?: string }) {
    // The backend grant comes first: validation fails closed on invalid
    // roots (empty/NUL/relative/missing/non-dir), and the grant binds the
    // root for the service. A failed grant leaves the current
    // project untouched.
    const grant = await openProjectRoot(r);
    if (!grant.ok || !grant.path || !grant.rootId) {
      const reason = (grant.error ?? 'grant failed').slice(0, 200);
      const msg = 'open refused: ' + reason;
      workspace.setStatus(msg);
      emit({
        scope: 'fs',
        kind: 'error',
        actor: 'user',
        message: msg,
        event: { action: 'project.open-refused', root: r, error: reason },
      });
      return;
    }
    // The previous project's files close first (unsaved text is saved);
    // one that cannot be saved stays open and the switch is called off.
    if (!(await closeAll())) {
      const msg = 'open cancelled: an open file could not be saved';
      workspace.setStatus(msg);
      emit({
        scope: 'fs',
        kind: 'warn',
        actor: 'user',
        message: msg,
        event: { action: 'project.open-cancelled' },
      });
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
      watched: isWatched(canon, grant.watch),
    });
    // The previous project closes once no unsaved text is on its way there:
    // one that landed later would open it again.
    if (previous) void syncOverlays().then(() => closeProjectRoot(previous.rootId));
    // Drop the previous root's main file now: resolveMain below is async,
    // and a compile fired mid-switch must never see the old root's target.
    clearMainFile();
    // A freshly created project names its main file; record it under the
    // backend's root id before resolving.
    if (opts?.main) void setMainFile(grant.rootId, grant.path, opts.main);
    setRecentProjects(touchRecentProject(canon));
    await reloadTree(canon, false);
    workspace.setStatus('opened ' + canon);
    emit({
      scope: 'fs',
      kind: 'info',
      actor: 'user',
      message: 'opened ' + canon,
      event: { action: 'project.open', root: canon },
    });
    trash.clear();
    const m = await resolveMain(canon, grant.rootId, null);
    workspace.setStatus(
      m ? `opened ${canon} (main: ${m})` : `opened ${canon} (no main file found)`,
    );
    emit({
      scope: 'fs',
      kind: m ? 'success' : 'warn',
      actor: 'system',
      message: m ? 'main file ' + m : 'no main file found in ' + canon,
      event: { action: 'main.resolved', root: canon, mainFile: m },
    });
    // Open the main file on project select. No main → no document open:
    // the editor shows its empty pane.
    if (m) await handleSelect(m);
    // Compile on open, once the editor is populated, so the preview and
    // the article are current. `compile: false` (the first-launch tour)
    // builds only from a usable cache, never starting a cold build. Open
    // never fails because the compile did.
    if (m) void warmCompile(m, { rootId: grant.rootId, path: canon }, opts?.compile !== false);
  }

  async function open() {
    const r = await openProject();
    if (r) {
      await openRoot(r);
    } else {
      workspace.setStatus('open cancelled');
      emit({
        scope: 'fs',
        kind: 'warn',
        actor: 'user',
        message: 'cancelled',
        event: { action: 'project.open-cancelled' },
      });
    }
  }

  /** Open the welcome tour (written into app data the first time); `compile` builds it. */
  async function openWelcome(compile = true) {
    try {
      const c = await welcomeProject();
      emit({
        scope: 'app',
        kind: 'info',
        actor: 'system',
        message: 'welcome project: ' + c.root,
        event: { action: 'template.welcome', root: c.root },
      });
      await openRoot(c.root, { compile, main: c.main });
    } catch (e) {
      emit({
        scope: 'app',
        kind: 'error',
        actor: 'system',
        message: 'welcome project unavailable: ' + errorText(e),
        event: {
          action: 'template.create-failed',
          template: 'welcome',
          error: errorText(e),
        },
      });
    }
  }

  // Restore-on-launch: the most recent project that still resolves, else
  // the welcome tour (opened without starting the engine download). Runs
  // once, and does nothing once the user has opened a project; recents are
  // pruned only when every one fails validation.
  const restoredRef = useRef(false);
  useEffect(() => {
    if (restoredRef.current) return;
    restoredRef.current = true;
    void (async () => {
      const recents = getRecentProjects();
      const target = await launchTarget(recents, async (r) => {
        // Moved, deleted, or no longer grantable roots are stale.
        const grant = await openProjectRoot(r);
        if (grant.rootId) await closeProjectRoot(grant.rootId);
        return grant.path;
      });
      // A project the user opened while the recents were checked wins.
      if (workspace.get().project) return;
      if (target !== 'welcome') {
        await openRoot(target.open);
        return;
      }
      if (recents.length > 0) {
        setRecentProjects(pruneRecentProjects((kept) => !recents.includes(kept)));
      }
      await openWelcome(false);
    })();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  return { reloadTree, openRoot, open, openWelcome, recentProjects, setRecentProjects };
}
