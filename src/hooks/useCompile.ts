// useCompile.ts — the document on view and its compile, whoever asked for it.
//
// The document on view is the project's main file, or the file of Compile This
// File until the main file changes. How its compile goes is read from the
// session. The window's own are the starts not yet answered and compile on save.

import { useCallback, useEffect, useRef, useState } from 'react';
import { cancelJob, outputsFresh } from '../lib/compile';
import { runningOf } from '../lib/compileStatus';
import { loadSwitch, saveSwitch } from '../lib/prefs';
import { fileIn, partsOf, relOf, type ProjectFile } from '../lib/projectFile';
import { saveOpen } from '../lib/saveOpen';
import { request } from '../lib/service.tauri';
import { needsTexFiles } from '../lib/texFiles';
import { compileOf, isOpen } from '../lib/session';
import { workspace } from '../lib/workspace';
import { useLatest } from './useLatest';
import { compiledByHand, heardOf, jobTold, useSession } from './useSession';
import { useWorkspace } from './useWorkspace';

/** How long a compile waits for the session to have the saved text and the view. */
const SYNC_WAIT_MS = 1000;
/** A save compiles once this long has passed without another. */
const SAVES_SETTLE_MS = 1000;

/** Whether `rootId` is no longer the open project. */
const left = (rootId: string) => rootId !== workspace.get().project?.rootId;

interface UseCompileDeps {
  mainFile: ProjectFile | null;
  /** Gives the index the unsaved buffers as they are now. */
  syncOverlays: () => Promise<void>;
  /** Tells the session which file shows, by which it picks the main file. */
  reportView: () => Promise<unknown>;
}

export function useCompile({ mainFile, syncOverlays, reportView }: UseCompileDeps) {
  const rootId = useWorkspace((s) => s.project?.rootId ?? '');

  const byHand = useSession((s) => s.get(rootId)?.byHand);
  /** The document on view. */
  const view = byHand ? fileIn(rootId, byHand) : mainFile;
  const viewRel = view ? relOf(view) : undefined;
  const job = useSession((s) => compileOf(s.get(rootId), viewRel)?.job);
  const mainCompiling = useSession((s) => {
    const compile = compileOf(s.get(rootId), mainFile ? relOf(mainFile) : undefined);
    return compile !== undefined && isOpen(compile.job);
  });

  /** The compiles asked for that the session has not told of yet. */
  const [starts, setStarts] = useState<readonly { rootId: string; stop: AbortController }[]>([]);
  const starting = starts.some((s) => s.rootId === rootId);
  const running = runningOf(starting, job);

  /**
   * Compile `file`, or with null the main file as it is once the compile
   * starts. Resolves once the session told of it. `asked` says that the user
   * asked for it: then it downloads the TeX files when they are missing.
   * `saved` says that the disk has every text.
   */
  async function start(
    file: ProjectFile | null,
    { asked = false, saved = false } = {},
  ): Promise<void> {
    const { project, buffers } = workspace.get();
    if (!project) return;
    const { rootId, rel } = file ? partsOf(file) : { rootId: project.rootId, rel: null };
    const own = { rootId, stop: new AbortController() };
    const stopped = own.stop.signal;
    setStarts((all) => [...all, own]);
    try {
      if (!saved) {
        // The engine reads from disk. A file that fails to save stays unsaved.
        for (const [path, { dirty }] of buffers) if (dirty) await saveOpen(path).catch(() => {});
        // The session picks the main file by the view, and the checks before the
        // compile read the index. Neither holds a compile up when it is slow.
        const waited = new Promise((done) => setTimeout(done, SYNC_WAIT_MS));
        await Promise.race([Promise.allSettled([syncOverlays(), reportView()]), waited]);
      }
      const missing = asked ? null : await needsTexFiles();
      if (left(rootId) || stopped.aborted || missing) return;
      const { job, mainRel } = await request('compileStart', { rootId, mainRel: rel });
      // By then a main file that changed before the start is known too.
      await jobTold(job);
      compiledByHand(rootId, file && mainRel);
      if (stopped.aborted) await cancelJob(job).catch(() => {});
    } catch {
      // Refused: the log says why.
    } finally {
      setStarts((all) => all.filter((s) => s !== own));
    }
  }

  /** Stop every compile of the document on view, and those about to start. */
  const cancel = async () => {
    for (const s of starts) if (s.rootId === rootId) s.stop.abort();
    const open = (heardOf(rootId)?.compiles ?? []).filter(
      (c) => c.job.main === viewRel && isOpen(c.job),
    );
    // One that ended meanwhile cannot be stopped.
    await Promise.allSettled(open.map((c) => cancelJob(c.job.id)));
  };

  const [autoCompile, setAutoCompileState] = useState(() => loadSwitch('autoCompile'));
  const settling = useRef<ReturnType<typeof setTimeout>>(undefined);
  const savesSettled = useLatest((path: ProjectFile) => {
    // A file closed since, as by a switch of projects, compiles nothing.
    if (autoCompile && mainFile && workspace.get().buffers.has(path)) void start(null);
  });
  /** A save put new text in `path`: compile once saves settle, behind a compile that runs. */
  const compileAfterSave = useCallback(
    (path: ProjectFile) => {
      clearTimeout(settling.current);
      settling.current = setTimeout(() => savesSettled.current(path), SAVES_SETTLE_MS);
    },
    [savesSettled],
  );
  useEffect(() => () => clearTimeout(settling.current), []);
  const setAutoCompile = (on: boolean) => {
    setAutoCompileState(on);
    saveSwitch('autoCompile', on);
  };

  /**
   * Compile the main file of the project just opened. Without cached output it
   * skips (a cold build waits for the user's Ctrl+R) unless `cold` is set: a
   * project just created or opened by name.
   */
  async function warmCompile(main: ProjectFile, cold = false) {
    const { rootId } = partsOf(main);
    compiledByHand(rootId, null);
    const usable = cold || (await outputsFresh(main));
    if (usable && !left(rootId)) await start(null, { saved: true });
  }

  return {
    view,
    running,
    mainCompiling,
    compile: () => start(null, { asked: true }),
    handleCompileFile: (path: ProjectFile) => start(path, { asked: true }),
    warmCompile,
    cancel,
    autoCompile,
    setAutoCompile,
    compileAfterSave,
  };
}
