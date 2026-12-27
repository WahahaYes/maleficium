// useCompile.ts — the document on view and its compile, whoever asked for it.
//
// The document on view is the project's main file, or the file of Compile This
// File until the main file changes. How its compile goes is read from the
// session. The window's own are the starts not yet answered, compile on save,
// and which pre-compile findings it has popped up.

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { cancelJob, outputsFresh } from '../lib/compile';
import { statusLine } from '../lib/compileStatus';
import { DEVICE_PREF_KEYS, loadSwitch, saveSwitch } from '../lib/app-store';
import { errorText } from '../lib/errorText';
import { findingsKey, shouldPop, type PrecheckFindings } from '../lib/precheckPanel';
import type { PreviewSource } from '../lib/preview-bus';
import { joinPath, relUnder } from '../lib/paths';
import { saveOpen } from '../lib/saveOpen';
import { request } from '../lib/service.tauri';
import { needsTexFiles } from '../lib/texFiles';
import { compileOf, isOpen } from '../lib/session';
import { workspace } from '../lib/workspace';
import { useLatest } from './useLatest';
import { compiledByHand, heardOf, jobTold, readSession, useSession } from './useSession';
import { useWorkspace } from './useWorkspace';

/** How long a compile waits for the session to have the saved text and the view. */
const SYNC_WAIT_MS = 1000;
/** A save compiles once this long has passed without another. */
const SAVES_SETTLE_MS = 1000;
const NO_TEX_FILE = 'compile blocked: open a .tex file first';

/** Whether `rootId` is no longer the open project. */
const left = (rootId: string) => rootId !== workspace.get().project?.rootId;

export interface UseCompileDeps {
  /** The main file in its project. */
  mainDoc: PreviewSource | null;
  /** Gives the index the unsaved buffers as they are now. */
  syncOverlays: () => Promise<void>;
  /** Tells the session which file shows, by which it picks the main file. */
  reportView: () => Promise<void>;
}

export function useCompile({ mainDoc, syncOverlays, reportView }: UseCompileDeps) {
  const rootId = useWorkspace((s) => s.project?.rootId ?? '');
  const rootPath = useWorkspace((s) => s.project?.root ?? '');
  const said = useWorkspace((s) => s.status);
  const saidAt = useWorkspace((s) => s.statusAt);

  const byHand = useSession((s) => s.get(rootId)?.byHand);
  /** The document on view. */
  const view = useMemo(
    () => (byHand ? { rootId, rootPath, mainRel: byHand } : mainDoc),
    [byHand, rootId, rootPath, mainDoc],
  );
  const job = useSession((s) => compileOf(s.get(rootId), view?.mainRel)?.job);
  const jobAt = useSession((s) => compileOf(s.get(rootId), view?.mainRel)?.at ?? 0);
  const mainCompiling = useSession((s) => {
    const compile = compileOf(s.get(rootId), mainDoc?.mainRel);
    return compile !== undefined && isOpen(compile.job);
  });

  /** The compiles asked for that the session has not told of yet. */
  const [starts, setStarts] = useState<readonly { rootId: string; stop: AbortController }[]>([]);
  const starting = starts.some((s) => s.rootId === rootId);
  const remark = useWorkspace((s) => s.remark);
  const line = statusLine({ starting, job, jobAt, said, saidAt });
  const status = remark ? { ...line, message: `${line.message} (${remark})` } : line;

  const [precheckPopup, setPrecheckPopupState] = useState(() =>
    loadSwitch(DEVICE_PREF_KEYS.precheckPopup),
  );
  /** Finding-set key last popped per target. */
  const popped = useRef(new Map<string, string>());
  /** The document whose findings the panel shows, while it is the one on view. */
  const [panelOf, setPanelOf] = useState<string | null>(null);
  const precheck: PrecheckFindings | null =
    job && job.prechecks.length > 0
      ? { target: joinPath(rootPath, job.main), rootPath, findings: job.prechecks }
      : null;

  /**
   * Compile `file`, or with null the main file as it is once the compile
   * starts. Resolves once the session told of it. `asked` says that the user
   * asked for it: then it downloads the TeX files when they are missing, and
   * what the checks find pops up. `saved` says that the disk has every text.
   */
  async function start(file: string | null, { asked = false, saved = false } = {}): Promise<void> {
    const { project, buffers } = workspace.get();
    if (!project) {
      workspace.setStatus(NO_TEX_FILE);
      return;
    }
    const { rootId, root } = project;
    const rel = file && relUnder(root, file);
    if (file && !rel) {
      workspace.setStatus('compile blocked: the file is outside the project: ' + file);
      return;
    }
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
      if (left(rootId)) return;
      if (stopped.aborted) {
        workspace.setStatus('compile cancelled');
        return;
      }
      if (missing) {
        // A compile that runs is installing them, and says how far it is.
        if (!heardOf(rootId)?.compiles.some((c) => isOpen(c.job))) workspace.setStatus(missing);
        return;
      }
      const { job, mainRel, joined } = await request('compileStart', { rootId, mainRel: rel });
      // By then a main file that changed before the start is known too.
      await jobTold(job);
      compiledByHand(rootId, file && mainRel);
      if (stopped.aborted) await cancelJob(job).catch(() => {});
      if (!asked) return;
      // The job it joined has other findings now, and that event may come later.
      if (joined) await readSession();
      const compile = heardOf(rootId)?.compiles.find((c) => c.job.id === job);
      if (compile && !left(rootId)) popUp(joinPath(root, mainRel), compile.job.prechecks);
    } catch (e) {
      if (!left(rootId)) workspace.setStatus('compile failed: ' + errorText(e));
    } finally {
      setStarts((all) => all.filter((s) => s !== own));
    }
  }

  /** Open the panel on `findings`, unless it popped up with them for `target` before. */
  function popUp(target: string, findings: PrecheckFindings['findings']) {
    const key = findingsKey(findings);
    const lastShown = popped.current.get(target);
    if (!shouldPop({ enabled: precheckPopup, key, lastShown })) return;
    popped.current.set(target, key);
    setPanelOf(target);
  }

  /** Stop every compile of the document on view, and those about to start. */
  const cancel = async () => {
    for (const s of starts) if (s.rootId === rootId) s.stop.abort();
    const open = (heardOf(rootId)?.compiles ?? []).filter(
      (c) => c.job.main === view?.mainRel && isOpen(c.job),
    );
    await Promise.all(open.map((c) => cancelJob(c.job.id)));
  };

  const [autoCompile, setAutoCompileState] = useState(() =>
    loadSwitch(DEVICE_PREF_KEYS.autoCompile),
  );
  const settling = useRef<ReturnType<typeof setTimeout>>(undefined);
  const savesSettled = useLatest((path: string) => {
    // Without a main file every save would say so. A file closed since, as by a
    // switch of projects, compiles nothing.
    if (autoCompile && mainDoc && workspace.get().buffers.has(path)) void start(null);
  });
  /** A save put new text in `path`: compile once saves settle, behind a compile that runs. */
  const compileAfterSave = useCallback(
    (path: string) => {
      clearTimeout(settling.current);
      settling.current = setTimeout(() => savesSettled.current(path), SAVES_SETTLE_MS);
    },
    [savesSettled],
  );
  useEffect(() => () => clearTimeout(settling.current), []);
  const setAutoCompile = (on: boolean) => {
    setAutoCompileState(on);
    saveSwitch(DEVICE_PREF_KEYS.autoCompile, on);
  };

  const setPrecheckPopup = (on: boolean) => {
    setPrecheckPopupState(on);
    saveSwitch(DEVICE_PREF_KEYS.precheckPopup, on);
  };

  /**
   * Compile the main file of the project just opened. Without cached output it
   * skips (a cold build waits for the user's Ctrl+R) unless `cold` is set: a
   * project just created or opened by name.
   */
  async function warmCompile(mainRel: string, cold = false) {
    const rootId = workspace.get().project?.rootId;
    if (!rootId) return;
    compiledByHand(rootId, null);
    const usable = cold || (await outputsFresh(rootId, mainRel));
    if (left(rootId)) return;
    if (!usable) {
      workspace.setStatus('preview will build on first Compile (no cached output)');
      return;
    }
    await start(null, { saved: true });
  }

  return {
    view,
    status,
    mainCompiling,
    compile: () => start(null, { asked: true }),
    handleCompileFile: async (path: string) => {
      if (path.endsWith('.tex')) await start(path, { asked: true });
      else workspace.setStatus(NO_TEX_FILE);
    },
    warmCompile,
    cancel,
    autoCompile,
    setAutoCompile,
    compileAfterSave,
    precheck,
    precheckOpen: precheck !== null && panelOf === precheck.target,
    /** Open the panel on request (status-bar chip or Tools menu). */
    openPrecheck: () => setPanelOf(precheck?.target ?? null),
    closePrecheck: (dontShowAgain: boolean) => {
      setPanelOf(null);
      if (dontShowAgain) setPrecheckPopup(false);
    },
    precheckPopup,
    setPrecheckPopup,
  };
}
