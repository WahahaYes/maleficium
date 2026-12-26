// useProjectTree.ts — the open project: its file tree, watcher, and recents.
//
// Opening is grant-first: the backend validates and registers the root
// before the tree is touched, so an unreachable root fails first. The service
// watches the files while the project is open, and its session events say
// what others changed.

import { useCallback, useEffect, useRef, useState } from 'react';
import { errorText } from '../lib/errorText';
import { listDir1Level, openProject, type TreeEntry } from '../lib/files';
import { projectIndex } from '../lib/project-index';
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
import { openPaths, workspace } from '../lib/workspace';
import { changesSeen, hearsSession, useSession } from './useSession';
import { useWorkspace } from './useWorkspace';

export interface UseProjectTreeDeps {
  setTree: (v: TreeEntry[]) => void;
  /** Check open files that changed on disk. */
  checkExternal: (paths: readonly string[]) => Promise<void>;
  trash: FileHistory;
  resolveMain: (r: string, rootId: string, opened: string | null) => Promise<string | null>;
  /** Resolve the main file again after files changed. */
  refreshMain: () => void;
  clearMainFile: () => void;
  handleSelect: (path: string) => Promise<void>;
  warmCompile: (mainAbsPath: string, project: SessionRoot, cold?: boolean) => Promise<void>;
  /** Close every open file, saving its unsaved text; why one could not be saved and stays open, or null. */
  closeAll: () => Promise<string | null>;
  /** Give the index the unsaved text; `afresh` when it has none of this window's. */
  syncOverlays: (afresh?: boolean) => Promise<void>;
}

interface OpenOptions {
  /** Build the main file even without a usable cache. */
  compile?: boolean;
  /** The main file of a project just created. */
  main?: string;
  turn?: number;
}

/** Whether this window hears of changes to the open project's files. */
function isWatched(watch: Watch | null): boolean {
  return watch?.state === 'watching' && hearsSession();
}

export function useProjectTree(deps: UseProjectTreeDeps) {
  const {
    setTree,
    checkExternal,
    trash,
    resolveMain,
    refreshMain,
    clearMainFile,
    handleSelect,
    warmCompile,
    closeAll,
    syncOverlays,
  } = deps;
  const root = useWorkspace((s) => s.project?.root ?? null);
  const projectId = useWorkspace((s) => s.project?.rootId ?? null);

  /** Show the files of `r`; false when they cannot be listed, or `r` is no longer open. */
  const listTree = useCallback(
    async (r: string): Promise<boolean> => {
      const left = () => r !== workspace.get().project?.root;
      let t: TreeEntry[];
      try {
        t = await listDir1Level(r);
      } catch (e) {
        if (left()) return false;
        setTree([]);
        workspace.setStatus(`could not list ${r}: ${errorText(e, 120)}`);
        return false;
      }
      if (left()) return false;
      setTree(t);
      return true;
    },
    [setTree],
  );
  /** Files came, went or were renamed: list them, and look for the main file. */
  const reloadTree = useCallback(
    (r: string): Promise<boolean> => {
      refreshMain();
      return listTree(r);
    },
    [listTree, refreshMain],
  );

  /** The files the index knows of the open project, root-relative. */
  const listFiles = useCallback(async (): Promise<string[]> => {
    if (!projectId) return [];
    try {
      // The index keeps the old name of a file renamed or deleted here until
      // its unsaved text is lifted.
      await syncOverlays();
      const files = await projectIndex().findFiles(projectId, '', Number.MAX_SAFE_INTEGER);
      return files.map((f) => f.rel);
    } catch (e) {
      workspace.setStatus('could not list the project files: ' + errorText(e, 120));
      return [];
    }
  }, [projectId, syncOverlays]);

  // What others changed on disk (the window's own writes are left out): the
  // tree refreshes and the open files it touches are checked again. When
  // changes were missed, all of them do, and the watch may be over.
  const changed = useSession((s) => (projectId ? s.get(projectId)?.changed : undefined));
  const missed = useSession((s) => (projectId ? s.get(projectId)?.missed : undefined));
  useEffect(() => {
    if (!root || !projectId || !(changed?.size || missed)) return;
    changesSeen(projectId);
    const paths = [...(changed ?? [])].map((rel) => joinPath(root, rel));
    const open = openPaths(workspace.get());
    void reloadTree(root);
    void checkExternal(missed ? open : touched(open, paths));
    if (missed) {
      const { project } = workspace.get();
      void projectWatch(projectId).then((watch) => {
        // One opened again meanwhile has its own answer.
        if (project?.rootId !== projectId || project !== workspace.get().project) return;
        const watched = isWatched(watch);
        if (watched !== project.watched) workspace.setProject({ ...project, watched });
      });
    }
  }, [root, projectId, changed, missed, reloadTree, checkExternal]);

  // Recents for File > Open Recent as state. Restored entries re-validate
  // via stat.
  const [recentProjects, setRecentProjects] = useState<string[]>(() => getRecentProjects());
  /** The opens asked for so far, and the newest of them that was granted. */
  const asked = useRef(0);
  const newest = useRef(0);
  /** Whether a project asked for after `turn` was granted: the open of that turn stops. */
  const late = (turn: number) => turn < newest.current;
  /** Open project `r`: the previous project's files close, the main file
   *  opens and compiles (with `compile: false`, only from a usable cache).
   *  `turn` is when it was asked for: now, unless something came before it. */
  async function openRoot(
    r: string,
    { compile = true, main, turn = ++asked.current }: OpenOptions = {},
  ) {
    // The backend grant comes first: validation fails closed on invalid
    // roots (empty/NUL/relative/missing/non-dir), and the grant binds the
    // root for the service. A failed grant leaves the current
    // project untouched.
    const grant = await openProjectRoot(r);
    if (!grant.ok || !grant.path || !grant.rootId) {
      const reason = (grant.error ?? 'grant failed').slice(0, 200);
      if (!late(turn)) workspace.setStatus('open refused: ' + reason);
      return;
    }
    newest.current = Math.max(newest.current, turn);
    // The previous project's files close first (unsaved text is saved);
    // one that cannot be saved stays open and the switch is called off.
    const unsaved = late(turn) ? null : await closeAll();
    if (unsaved !== null || late(turn)) {
      if (!late(turn)) workspace.setStatus('open cancelled: ' + unsaved);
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
      watched: isWatched(grant.watch),
    });
    // The previous project closes once no unsaved text is on its way there:
    // one that landed later would open it again.
    if (previous) void syncOverlays().then(() => closeProjectRoot(previous.rootId));
    // Drop the previous root's main file now: resolveMain below is async,
    // and a compile fired mid-switch must never see the old root's target.
    clearMainFile();
    setRecentProjects(touchRecentProject(canon));
    trash.clear();
    // A freshly created project names its main file; record it under the
    // backend's root id before resolving.
    const unrecorded = main ? await setMainFile(grant.rootId, canon, main) : null;
    if (late(turn)) return;
    /** Added to what the open or its compile said last, which would cover it. */
    const sayUnrecorded = () => {
      if (!unrecorded || late(turn)) return;
      workspace.setStatus(`${workspace.get().status}; ${unrecorded}`);
    };
    // A folder that cannot be listed has said so, and has no file to open.
    if (!(await listTree(canon))) {
      sayUnrecorded();
      return;
    }
    workspace.setStatus('opened ' + canon);
    const m = await resolveMain(canon, grant.rootId, null);
    if (late(turn)) return;
    workspace.setStatus(
      m ? `opened ${canon} (main: ${m})` : `opened ${canon} (no main file found)`,
    );
    // Open the main file on project select. No main → no document open:
    // the editor shows its empty pane.
    if (m) await handleSelect(m);
    if (late(turn)) return;
    // Compile on open, once the editor is populated, so the preview and
    // the article are current. `compile: false` (the first-launch tour)
    // builds only from a usable cache, never starting a cold build. Open
    // never fails because the compile did.
    const project = { rootId: grant.rootId, path: canon };
    const built = m ? warmCompile(m, project, compile) : Promise.resolve();
    void built.then(sayUnrecorded);
  }

  async function open() {
    const r = await openProject();
    if (r) {
      await openRoot(r);
    } else {
      workspace.setStatus('open cancelled');
    }
  }

  /** Open the welcome tour (written into app data the first time); `compile` builds it. */
  async function openWelcome(compile = true, turn = ++asked.current) {
    try {
      const c = await welcomeProject();
      await openRoot(c.root, { compile, main: c.main, turn });
    } catch (e) {
      if (!late(turn)) workspace.setStatus('welcome project unavailable: ' + errorText(e));
    }
  }

  // Restore-on-launch: the most recent project that still resolves, else
  // the welcome tour (opened without starting the engine download). Runs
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
        await openRoot(target.open, { turn });
        return;
      }
      if (recents.length > 0) {
        setRecentProjects(pruneRecentProjects((kept) => !recents.includes(kept)));
      }
      await openWelcome(false, turn);
    })();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  return { reloadTree, listFiles, openRoot, open, openWelcome, recentProjects, setRecentProjects };
}
