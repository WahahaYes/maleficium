// useProject.ts — opening a project, and the ones opened before.
//
// The service grants the folder first, so one that cannot be opened leaves the
// open project alone. Of the opens under way the one asked for last wins, and
// one at a time takes the place of the open project.

import { useEffect, useRef, useState } from 'react';
import { pickDirectory } from '../lib/dialogs.tauri';
import { errorText } from '../lib/errorText';
import { openFile, refreshTree } from '../lib/files';
import { readPref, writePref } from '../lib/prefs';
import type { ProjectInfo } from '../lib/generated/api';
import { fileIn } from '../lib/projectFile';
import { request } from '../lib/service.tauri';
import { tell } from '../lib/tell';
import { inOpenProject, workspace } from '../lib/workspace';
import { closeAll } from './useBufferManager';

const MAX_RECENTS = 10;

/** Take back one open of a project, and this window's unsaved text in it. */
const close = (rootId: string) => request('projectClose', { rootId }).catch(() => {});

function storedRecents(): string[] {
  try {
    return JSON.parse(readPref('recentProjects') ?? '[]') as string[];
  } catch {
    return [];
  }
}

export function useProject({
  compileOpened,
  syncOverlays,
}: {
  /** Compile the main file of the project that was just opened. */
  compileOpened: () => Promise<void>;
  /** Give the index the unsaved text; `afresh` when it has none of this window's. */
  syncOverlays: (afresh?: boolean) => Promise<void>;
}) {
  /** The folders of the projects opened last, the newest first. */
  const [recents, setRecents] = useState(storedRecents);
  const latest = useRef(recents);
  const keepRecents = (roots: string[]) => {
    latest.current = roots.slice(0, MAX_RECENTS);
    setRecents(latest.current);
    writePref('recentProjects', JSON.stringify(latest.current));
  };

  /** The opens asked for so far, and the last asked for of those that were granted. */
  const asked = useRef(0);
  const granted = useRef(0);
  const switching = useRef<Promise<unknown>>(Promise.resolve());

  /** Open the project at `path` in place of the open one; false when it cannot be opened. */
  async function openRoot(path: string, turn = ++asked.current, fails = tell): Promise<boolean> {
    const opened = await request('projectOpen', { path }).catch((e: unknown) => {
      fails(`Could not open ${path}: ${errorText(e)}`);
    });
    if (!opened) return false;
    granted.current = Math.max(granted.current, turn);
    const switched = switching.current.catch(() => {}).then(() => switchTo(opened, turn));
    switching.current = switched;
    // Out of the queue: a folder that never answers would hold up the next open.
    if (await switched) await show(opened);
    return true;
  }

  /** Whether the project took the place of the open one. */
  async function switchTo({ rootId, path: root }: ProjectInfo, turn: number): Promise<boolean> {
    // A file that cannot be saved stays open, and with it its project.
    if (turn < granted.current || (await closeAll()) !== null) {
      // Opening dropped this window's unsaved text there, and it may be the same one.
      await close(rootId);
      await syncOverlays(true);
      return false;
    }
    const previous = workspace.get().project;
    workspace.setProject({ root, rootId });
    // Once no unsaved text is on its way there: that would open it again.
    if (previous) void syncOverlays().then(() => close(previous.rootId));
    keepRecents([root, ...latest.current.filter((r) => r !== root)]);
    return true;
  }

  async function show({ rootId, main }: ProjectInfo) {
    await refreshTree();
    if (!main.rel) return;
    const file = fileIn(rootId, main.rel);
    await openFile(file);
    if (inOpenProject(file)) void compileOpened();
  }

  /** The welcome project, which is made in the app's data folder the first time. */
  const openWelcome = async (turn = ++asked.current) => {
    const params = { template: 'welcome', parent: null, name: null };
    // The log says why there is none.
    const made = await request('templateCreate', params).catch(() => null);
    if (made) await openRoot(made.path, turn);
  };

  // At the start: the newest project that is still there, else the welcome one,
  // unless the user opens another meanwhile.
  const started = useRef(false);
  useEffect(() => {
    if (started.current) return;
    started.current = true;
    void (async () => {
      const turn = ++asked.current;
      for (const root of latest.current) if (await openRoot(root, turn, () => {})) return;
      if (granted.current < turn) await openWelcome(turn);
    })();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  return {
    recents,
    clearRecents: () => keepRecents([]),
    openRoot: (path: string) => openRoot(path),
    openWelcome: () => openWelcome(),
    open: async () => {
      const path = await pickDirectory();
      if (path) await openRoot(path);
    },
  };
}
