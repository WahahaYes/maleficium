// useCompile.ts — the window's compiles and their status.
//
// One run at a time: `phaseRef` gates reentrancy and leads `compilePhase` by
// a tick, so a second trigger is rejected before React re-renders. Dirty
// buffers are persisted before the engine reads the tree. Each run is a
// compile job of the service, followed on the session's events and cancelled by id.

import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import {
  cancelJob,
  compiledOk,
  compileJob,
  compileLogText,
  type CompiledOutput,
  outputsFresh,
  refusedOutcome,
} from '../lib/compile';
import { foldProgress, IDLE_PROGRESS, progressLabel } from '../lib/compileProgress';
import { INITIAL_AUTO, parseAutoCompile, stepAuto, type AutoInput } from '../lib/autoCompile';
import { DEVICE_PREF_KEYS, store } from '../lib/app-store';
import type { CompileOutcome } from '../lib/generated/api';
import type { Finding } from '../lib/generated/structure';
import { findingsKey, loadPrecheckPopup, savePrecheckPopup, shouldPop } from '../lib/precheckPanel';
import { saveOpen } from '../lib/saveOpen';
import { sourceFor, type PreviewSource, type SessionRoot } from '../lib/preview-bus';
import { relUnder } from '../lib/paths';
import { workspace } from '../lib/workspace';
import { useLatest } from './useLatest';
import { useWorkspace } from './useWorkspace';

/** How long a compile waits for the index to have the saved text. */
const SYNC_WAIT_MS = 1000;
const NO_TEX_FILE = 'compile blocked: open a .tex file first';

/** The compile lifecycle. `phaseRef` leads this state by a tick. */
export type CompilePhase = 'idle' | 'compiling' | 'success' | 'failure';

/** The latest run's pre-compile findings; `path`s are relative to `rootPath`. */
export interface PrecheckFindings {
  target: string;
  rootPath: string;
  findings: Finding[];
}

/** What this window last built, and the main file it shows in place of. */
export interface Built {
  source: PreviewSource;
  main: PreviewSource | null;
}

export interface UseCompileDeps {
  mainFile: string | null;
  /** The main file in its project: a new object each time it changes. */
  mainDoc: PreviewSource | null;
  /** Gives the index the unsaved buffers as they are now. */
  syncOverlays: () => Promise<void>;
}

export function useCompile(deps: UseCompileDeps) {
  const { mainFile, mainDoc, syncOverlays } = deps;

  const projectId = useWorkspace((s) => s.project?.rootId ?? null);

  const [compilePhase, setCompilePhase] = useState<CompilePhase>('idle');
  /** What the last compile said as it ended. */
  const [outcome, setOutcome] = useState<string | null>(null);
  const [compileTimer, setCompileTimer] = useState(0);
  const [compileStart, setCompileStart] = useState<number | null>(null);
  /** The latest successful run's line and pdf, for the status tooltip. */
  const [compiled, setCompiled] = useState<CompiledOutput | null>(null);
  /** The latest successful run's file, as the session names it. */
  const [built, setBuilt] = useState<Built | null>(null);
  const [progress, setProgress] = useState(IDLE_PROGRESS);
  const [precheck, setPrecheck] = useState<PrecheckFindings | null>(null);
  const [precheckOpen, setPrecheckOpen] = useState(false);
  const [precheckPopup, setPrecheckPopupState] = useState(loadPrecheckPopup);
  /** Finding-set key last popped per target. */
  const precheckShownRef = useRef(new Map<string, string>());

  /** The running compile's job, once its start answered. */
  const jobRef = useRef<string | null>(null);
  /** A cancel asked before the running compile's start answered. */
  const cancelAskedRef = useRef(false);
  /** Stop the running compile, now or as soon as its start answers, and the one waiting for it. */
  const cancel = async () => {
    wantedRef.current = null;
    if (jobRef.current) await cancelJob(jobRef.current);
    else if (phaseRef.current === 'compiling') cancelAskedRef.current = true;
  };

  /** What Compile builds: the main file, else the document showing. */
  const mainRef = useLatest(mainFile);
  const mainDocRef = useLatest(mainDoc);
  const compileTarget = () => mainRef.current ?? workspace.get().active?.path ?? null;

  // Auto-compile on save: the scheduler folds saves and every run's start
  // and finish; a timer wakes it when an armed run falls due.
  const [autoCompile, setAutoCompileState] = useState(() => {
    try {
      return parseAutoCompile(store().get(DEVICE_PREF_KEYS.autoCompile));
    } catch {
      // No app store configured: the default (on).
      return true;
    }
  });
  const autoRef = useRef({ ...INITIAL_AUTO, enabled: autoCompile });
  // Path of the save that armed the pending run: a file closed since
  // (e.g. close-all persists, then evicts) must not fire it.
  const savePathRef = useRef<string | null>(null);
  // The auto-run's action, against the latest render (filled after each commit).
  const autoFireRef = useRef<() => void>(() => {});
  const autoTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const feedAuto = useRef((i: AutoInput) => {
    const r = stepAuto(autoRef.current, i);
    autoRef.current = r.state;
    if (r.fire) autoFireRef.current();
    if (autoTimerRef.current) clearTimeout(autoTimerRef.current);
    autoTimerRef.current = null;
    const due = autoRef.current.dueAt;
    if (due != null) {
      autoTimerRef.current = setTimeout(
        () => feedAuto.current({ kind: 'tick', at: Date.now() }),
        Math.max(0, due - Date.now()),
      );
    }
  });
  /** A save put new text in `path`: compile once saves settle. */
  const compileAfterSave = useCallback((path: string) => {
    savePathRef.current = path;
    feedAuto.current({ kind: 'save', at: Date.now() });
  }, []);

  // Every compile goes through here. Only warm-open sets `skipPersist` (the
  // target was just read from disk). A call while one is running waits, so
  // warm-open and a double Ctrl+R never start two engines; the gate is a ref
  // so two calls in the same tick still collapse. `targetOf` is asked as the
  // compile starts: the main file can change while it waits.
  const phaseRef = useRef<CompilePhase>('idle');
  /** The compile last asked for while another ran. */
  const wantedRef = useRef<{ rootId?: string; start: () => void } | null>(null);
  async function runCompile(
    targetOf: () => string | null,
    opts?: { skipPersist?: boolean; root?: SessionRoot; popup?: boolean; byHand?: boolean },
  ): Promise<void> {
    if (phaseRef.current === 'compiling') {
      const start = () => void runCompile(targetOf, opts);
      wantedRef.current = { rootId: workspace.get().project?.rootId, start };
      return;
    }
    const target = targetOf();
    const main = mainDocRef.current;
    phaseRef.current = 'compiling';
    cancelAskedRef.current = false;
    const finish = (phase: CompilePhase) => {
      phaseRef.current = phase;
      setCompilePhase(phase);
    };
    // The document this run compiles: fixed for the whole run, whatever is
    // opened while the engine works.
    const doc = workspace.get();
    const project: SessionRoot | null =
      opts?.root ?? (doc.project ? { rootId: doc.project.rootId, path: doc.project.root } : null);
    const { buffers, active } = doc;
    const noText = !opts?.root && active !== null && active.kind !== 'text';
    const conclude = (text: string) => {
      setOutcome(text);
      workspace.setStatus(text);
    };
    if (noText || !target) {
      finish('failure');
      conclude(NO_TEX_FILE);
      return;
    }
    feedAuto.current({ kind: 'start' });
    setProgress(IDLE_PROGRESS);
    finish('compiling');
    // runCompile runs from handlers only; the compiler treats an unmemoized
    // hook function as possibly running during render.
    // eslint-disable-next-line react-hooks/purity -- not called during render (above)
    const t0 = Date.now();
    setCompileStart(t0);
    setCompileTimer(0);
    workspace.setStatus('compiling...');
    // Write-then-compile: the engine reads from disk, so every dirty buffer
    // goes to its own file first and \input parts compile from disk. A
    // file that fails to save stays dirty. Warm skips this (disk is fresh,
    // warm never writes).
    if (opts?.skipPersist !== true) {
      for (const [p, buf] of buffers) {
        if (!buf.dirty) continue;
        try {
          await saveOpen(p);
        } catch {
          /* stays dirty */
        }
      }
      // The checks before the compile read the index. They inform, never
      // block, so an index that fails or is slow holds up no compile.
      const waited = new Promise((done) => setTimeout(done, SYNC_WAIT_MS));
      await Promise.race([Promise.allSettled([syncOverlays()]), waited]);
    }
    // The backend compiles by session root: a target outside every granted
    // root fails here, never reaching the engine.
    const src = sourceFor(target, project ? [project] : []);
    // The session names a link by its target; the tree can compile the link.
    let mainRel = src?.mainRel;
    let r: CompileOutcome;
    // The window can go to another project while files are saved or the engine works.
    const left = () => src !== null && src.rootId !== workspace.get().project?.rootId;
    if (!src) r = refusedOutcome('compile target is outside the project: ' + target);
    else if (left()) r = refusedOutcome('another project was opened');
    else {
      try {
        r = await compileJob(src.rootId, src.mainRel, {
          // Pre-compile checks list every dependency problem at once; the
          // compile itself stops at the first. They inform, never block.
          started: ({ job, mainRel: named, prechecks }) => {
            jobRef.current = job;
            mainRel = named;
            if (left()) return;
            showFindings(
              { target, rootPath: src.rootPath, findings: prechecks },
              opts?.popup ?? !opts?.skipPersist,
            );
          },
          line: ({ signal }) => {
            if (signal) setProgress((p) => foldProgress(p, signal));
          },
          cancelAsked: () => cancelAskedRef.current,
        });
      } catch (e) {
        // Refused before the engine ran (target outside the root).
        r = refusedOutcome(String(e));
      }
    }
    jobRef.current = null;
    const here = !left();
    const pdf = compiledOk(r) ? r.pdfPath : null;
    const logText = compileLogText(r, src?.mainRel);
    finish(!here ? 'idle' : pdf ? 'success' : 'failure');
    setCompileStart(null);
    if (here) {
      const spawnFailed = r.failure === 'spawn-failed';
      conclude(spawnFailed ? r.message + ' (engine sidecar failed to start)' : logText);
      setCompiled(pdf ? { text: logText, pdfUrl: pdf } : null);
      if (pdf && src && mainRel) {
        // A file compiled by hand shows, whatever became the main file meanwhile.
        const shownFor = opts?.byHand ? mainDocRef.current : main;
        setBuilt({ source: { ...src, mainRel }, main: shownFor });
      }
    }
    // Every start gets its finish: the auto-run counts on it.
    // eslint-disable-next-line react-hooks/purity -- not called during render (above)
    feedAuto.current({ kind: 'finish', at: Date.now() });
    const wanted = wantedRef.current;
    wantedRef.current = null;
    const now = workspace.get().project;
    // One asked for in the project this run began in is dropped, for another file too.
    if (wanted && now !== doc.project && now?.rootId === wanted.rootId) wanted.start();
  }

  async function compile(popup = true) {
    await runCompile(compileTarget, { popup });
  }

  useLayoutEffect(() => {
    autoFireRef.current = () => {
      // A main file from before a root switch must never auto-fire: the
      // backend would refuse it as outside the project.
      const { project, buffers, active } = workspace.get();
      if (mainFile && project && relUnder(project.root, mainFile) === null) {
        return;
      }
      const saved = savePathRef.current;
      if (saved && !buffers.has(saved)) return;
      const target = mainFile ?? active?.path;
      if (!target) return;
      void compile(false);
    };
  });
  // A project switch starts the auto-run and the pre-compile findings afresh.
  useEffect(() => feedAuto.current({ kind: 'reset' }), [projectId]);
  const [checkedProject, setCheckedProject] = useState(projectId);
  if (projectId !== checkedProject) {
    setCheckedProject(projectId);
    setPrecheck(null);
    setPrecheckOpen(false);
  }

  /** Record a run's findings and pop the panel when the pop rule says so. */
  function showFindings(p: PrecheckFindings, popup: boolean) {
    if (p.findings.length === 0) {
      setPrecheck(null);
      setPrecheckOpen(false);
      return;
    }
    setPrecheck(p);
    const key = findingsKey(p.findings);
    const shown = precheckShownRef.current;
    if (shouldPop({ enabled: precheckPopup, popup, key, lastShown: shown.get(p.target) })) {
      shown.set(p.target, key);
      setPrecheckOpen(true);
    }
  }
  /** Open the panel on request (status-bar chip or Tools menu). */
  const openPrecheck = () => {
    if (precheck) setPrecheckOpen(true);
  };
  const setPrecheckPopup = (on: boolean) => {
    setPrecheckPopupState(on);
    savePrecheckPopup(on);
  };
  const closePrecheck = (dontShowAgain: boolean) => {
    setPrecheckOpen(false);
    if (dontShowAgain) setPrecheckPopup(false);
  };
  const setAutoCompile = (on: boolean) => {
    setAutoCompileState(on);
    feedAuto.current({ kind: 'enable', on });
    try {
      store().set(DEVICE_PREF_KEYS.autoCompile, String(on));
    } catch {
      // No app store configured: the toggle lasts for this session only.
    }
  };

  // Background compile after an open. Without fresh cached output it skips
  // (a cold build waits for the user's Ctrl+R) unless `cold` is set: a
  // project just created or opened by name. It pops no pre-compile
  // warnings. `project` is passed in because this closure has not seen the
  // new root yet.
  async function warmCompile(mainAbsPath: string, project: SessionRoot, cold = false) {
    const src = sourceFor(mainAbsPath, [project]);
    const usable = src != null && (cold || (await outputsFresh(src.rootId, src.mainRel)));
    if (project.rootId !== workspace.get().project?.rootId) return;
    if (!usable) {
      workspace.setStatus('preview will build on first Compile (no cached output)');
      return;
    }
    await runCompile(() => mainRef.current ?? mainAbsPath, { skipPersist: true, root: project });
  }

  async function handleCompileFile(path: string) {
    if (!path.endsWith('.tex')) {
      workspace.setStatus(NO_TEX_FILE);
      return;
    }
    await runCompile(() => path, { byHand: true });
  }

  useEffect(() => {
    const t = setInterval(() => {
      if (compileStart != null) setCompileTimer(Math.floor((Date.now() - compileStart) / 1000));
    }, 500);
    return () => clearInterval(t);
  }, [compileStart]);

  return {
    compile,
    cancel,
    compilePhase,
    outcome,
    compileTimer,
    compiled,
    built,
    progress: progressLabel(progress),
    autoCompile,
    setAutoCompile,
    compileAfterSave,
    warmCompile,
    handleCompileFile,
    precheck,
    precheckOpen,
    openPrecheck,
    closePrecheck,
    precheckPopup,
    setPrecheckPopup,
  };
}
