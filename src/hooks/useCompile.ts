// useCompile.ts — the window's compiles and their status.
//
// One run at a time: `phaseRef` gates reentrancy and leads `compilePhase` by
// a tick, so a second trigger is rejected before React re-renders. Dirty
// buffers are persisted before the engine reads the tree. Each run is a
// compile job of the service, followed on the session's events and cancelled by id.

import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import {
  cancelJob,
  compiledOk,
  compileJob,
  compileLogText,
  failureLine,
  type CompiledOutput,
  describeFinding,
  missingLine,
  outputsFresh,
  refusedOutcome,
} from '../lib/compile';
import { emit } from '../lib/events';
import { lineForwarder, startFrameProbe } from '../lib/compileRun';
import { foldProgress, IDLE_PROGRESS, progressLabel } from '../lib/compileProgress';
import { INITIAL_AUTO, parseAutoCompile, stepAuto, type AutoInput } from '../lib/autoCompile';
import { DEVICE_PREF_KEYS, store } from '../lib/app-store';
import { transport } from '../lib/event-transport';
import type { Actor, CompileBlockedReason, PrecheckPanelVia } from '../lib/generated/events';
import type { CompileOutcome } from '../lib/generated/api';
import type { Finding } from '../lib/generated/structure';
import { findingsKey, loadPrecheckPopup, savePrecheckPopup, shouldPop } from '../lib/precheckPanel';
import { saveTex } from '../lib/files';
import { sourceFor, type PreviewSource, type SessionRoot } from '../lib/preview-bus';
import { relUnder } from '../lib/paths';
import { workspace } from '../lib/workspace';
import { useWorkspace } from './useWorkspace';

/** The compile lifecycle. `phaseRef` leads this state by a tick. */
export type CompilePhase = 'idle' | 'compiling' | 'success' | 'failure';

/** The latest run's pre-compile findings; `path`s are relative to `rootPath`. */
export interface PrecheckFindings {
  target: string;
  rootPath: string;
  findings: Finding[];
}

export interface UseCompileDeps {
  mainFile: string | null;
  setLogCollapsed: (v: boolean) => void;
}

export function useCompile(deps: UseCompileDeps) {
  const { mainFile, setLogCollapsed } = deps;

  const projectId = useWorkspace((s) => s.project?.rootId ?? null);

  const [compilePhase, setCompilePhase] = useState<CompilePhase>('idle');
  const [compileTimer, setCompileTimer] = useState(0);
  const [compileStart, setCompileStart] = useState<number | null>(null);
  /** The latest successful run's line and pdf, for the status tooltip. */
  const [compiled, setCompiled] = useState<CompiledOutput | null>(null);
  /** The main file of the latest successful run, as the session names it. */
  const [built, setBuilt] = useState<PreviewSource | null>(null);
  const [progress, setProgress] = useState(IDLE_PROGRESS);
  const [precheck, setPrecheck] = useState<PrecheckFindings | null>(null);
  const [precheckOpen, setPrecheckOpen] = useState(false);
  const [precheckPopup, setPrecheckPopupState] = useState(loadPrecheckPopup);
  /** Finding-set key last popped per target. */
  const precheckShownRef = useRef(new Map<string, string>());
  /** Emit a compile event that also moves the live progress line. */
  const emitProgress = (e: Parameters<typeof emit>[0]) => {
    emit(e);
    setProgress((p) => foldProgress(p, e.event));
  };

  /** The running compile's job, once its start answered. */
  const jobRef = useRef<string | null>(null);
  /** A cancel asked before the running compile's start answered. */
  const cancelAskedRef = useRef(false);
  /** Stop the running compile, now or as soon as its start answers. */
  const cancel = async () => {
    if (jobRef.current) await cancelJob(jobRef.current);
    else if (phaseRef.current === 'compiling') cancelAskedRef.current = true;
  };
  /**
   * The run's problems onto the bus, root-relative to its root: the service's
   * diagnostics (engine errors plus TeX's warnings, as agents see them over
   * MCP).
   */
  const publishProblems = (src: PreviewSource | null, r: CompileOutcome, actor: Actor) => {
    if (!src) return;
    for (const d of r.diagnostics.slice(0, 100)) {
      emit({
        scope: 'compile',
        kind: d.external || d.severity === 'warning' ? 'warn' : 'error',
        actor,
        message: `${d.path ?? '(outside project)'}:${d.line} ${d.message}`,
        event: { action: 'compile.problem', rootId: src.rootId, ...d },
      });
    }
  };

  /** What Compile builds: the main file, else the document showing. */
  const compileTarget = () => mainFile ?? workspace.get().active?.path ?? null;

  async function compile(popup = true) {
    await runCompile(compileTarget(), { popup });
  }

  // Every compile goes through here. Only warm-open sets `skipPersist` (the
  // target was just read from disk). A call while one is running returns
  // false, so warm-open and a double Ctrl+R never start two engines; the
  // gate is a ref so two calls in the same tick still collapse.
  const phaseRef = useRef<CompilePhase>('idle');
  /** The compile the last project to open waits for, while another's runs. */
  const wantedRef = useRef<{ target: string; project: SessionRoot } | null>(null);
  async function runCompile(
    target: string | null,
    opts?: { skipPersist?: boolean; root?: SessionRoot; popup?: boolean },
  ): Promise<boolean> {
    if (phaseRef.current === 'compiling') return false;
    phaseRef.current = 'compiling';
    cancelAskedRef.current = false;
    // Warm-open runs on its own; every other run is someone's request.
    const actor: Actor = opts?.skipPersist ? 'system' : 'user';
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
    const block = (reason: CompileBlockedReason) => {
      emit({
        scope: 'compile',
        kind: 'error',
        actor,
        message: 'compile blocked: open a .tex file first',
        event: { action: 'compile.blocked', reason },
      });
      finish('failure');
      workspace.setStatus('compile blocked: open a .tex file first');
      return false;
    };
    if (!opts?.root && active && active.kind !== 'text') {
      return block(active.kind === 'large' ? 'large-placeholder' : 'non-text-selection');
    }
    if (!target) return block('no-document');
    emitProgress({
      scope: 'compile',
      kind: 'progress',
      actor,
      message: 'compiling ' + target,
      event: { action: 'compile.start', target },
    });
    finish('compiling');
    // runCompile runs from handlers only; the compiler treats an unmemoized
    // hook function as possibly running during render.
    // eslint-disable-next-line react-hooks/purity -- not called during render (above)
    const t0 = Date.now();
    const elapsedMs = () => Date.now() - t0;
    setCompileStart(t0);
    setCompileTimer(0);
    workspace.setStatus('compiling...');
    const stopProbe = startFrameProbe();
    // Write-then-compile: the engine reads from disk, so every dirty buffer
    // goes to its own file first and \input parts compile from disk. A
    // file that fails to save stays dirty. Warm skips this (disk is fresh,
    // warm never writes).
    if (opts?.skipPersist !== true) {
      const saved: string[] = [];
      for (const [p, buf] of buffers) {
        if (!buf.dirty) continue;
        try {
          await saveTex(p, buf.value, buf.disk);
          saved.push(p);
        } catch {
          /* stays dirty */
        }
      }
      for (const p of saved) workspace.markSaved(p);
    }
    // The backend compiles by session root: a target outside every granted
    // root fails here, never reaching the engine.
    const src = sourceFor(target, project ? [project] : []);
    // The session names a link by its target; the tree can compile the link.
    let mainRel = src?.mainRel;
    let r: CompileOutcome;
    // The window can go to another project while the engine works.
    const left = () => src !== null && src.rootId !== workspace.get().project?.rootId;
    if (!src) r = refusedOutcome('compile target is outside the project: ' + target);
    else {
      try {
        r = await compileJob(src.rootId, src.mainRel, {
          // Pre-compile checks list every dependency problem at once; the
          // compile itself stops at the first. They inform, never block.
          started: ({ job, mainRel: named, prechecks }) => {
            jobRef.current = job;
            mainRel = named;
            if (left()) return;
            for (const f of prechecks) {
              emit({
                scope: 'compile',
                kind: 'warn',
                actor,
                message: describeFinding(f),
                event: { action: 'compile.precheck', target, ...f },
              });
            }
            showFindings(
              { target, rootPath: src.rootPath, findings: prechecks },
              opts?.popup ?? !opts?.skipPersist,
              actor,
            );
          },
          line: lineForwarder(actor, emitProgress),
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
      workspace.setStatus(spawnFailed ? r.message + ' (engine sidecar failed to start)' : logText);
      setCompiled(pdf ? { text: logText, pdfUrl: pdf } : null);
      if (pdf && src && mainRel) setBuilt({ ...src, mainRel });
      setLogCollapsed(false);
      const line = missingLine(r.missing, pdf !== null);
      if (r.missing && line) {
        emit({
          scope: 'compile',
          kind: line.kind,
          actor,
          message: line.message,
          event: {
            action: 'compile.missing',
            target,
            file: r.missing.file ?? null,
            reason: r.missing.reason,
          },
        });
      }
    }
    // Every start gets its finish: the auto-run counts on it.
    const failed = r.failure === 'cancelled' ? 'info' : 'error';
    emit({
      scope: 'compile',
      kind: !here ? 'info' : pdf ? 'success' : failed,
      actor,
      message: pdf ? 'compiled ' + pdf : failureLine(r).slice(0, 300),
      event: {
        action: 'compile.finish',
        target,
        ms: elapsedMs(),
        ...(pdf ? { ok: true, pdfUrl: pdf } : { ok: false, reason: r.failure ?? 'engine-error' }),
      },
    });
    if (here) publishProblems(src, r, actor);
    const maxGap = stopProbe();
    emit({
      scope: 'compile',
      kind: 'info',
      actor: 'system',
      message: `main-thread max frame ${maxGap}ms during compile`,
      event: { action: 'compile.frame-probe', maxFrameMs: maxGap },
    });
    const wanted = wantedRef.current;
    wantedRef.current = null;
    const now = workspace.get().project;
    // One asked for in the project this run began in is answered by it.
    if (wanted && now !== doc.project && now?.rootId === wanted.project.rootId) {
      void runCompile(wanted.target, { skipPersist: true, root: wanted.project });
    }
    return true;
  }

  // Auto-compile on save: the scheduler folds saves and every run's start
  // and finish off the bus; a timer wakes it when an armed run falls due.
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
      emit({
        scope: 'compile',
        kind: 'info',
        actor: 'system',
        message: 'auto-compile after save: ' + target,
        event: { action: 'compile.auto', target },
      });
      void compile(false);
    };
  });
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
  useEffect(
    () =>
      transport().subscribe((e) => {
        const a = e.event.action;
        // A save that wrote what was already on disk has nothing to build.
        if (a === 'file.save' && e.event.changed) {
          savePathRef.current = e.event.path;
          feedAuto.current({ kind: 'save', at: Date.now(), path: e.event.path });
        } else if (a === 'compile.start') feedAuto.current({ kind: 'start' });
        else if (a === 'compile.finish') feedAuto.current({ kind: 'finish', at: Date.now() });
      }),
    [],
  );
  // A project switch starts the auto-run and the pre-compile findings afresh.
  useEffect(() => feedAuto.current({ kind: 'reset' }), [projectId]);
  const [checkedProject, setCheckedProject] = useState(projectId);
  if (projectId !== checkedProject) {
    setCheckedProject(projectId);
    setPrecheck(null);
    setPrecheckOpen(false);
  }

  /** Record a run's findings and pop the panel when the pop rule says so. */
  function showFindings(p: PrecheckFindings, popup: boolean, actor: Actor) {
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
      announcePanel(p, 'auto', actor);
    }
  }
  function announcePanel(p: PrecheckFindings, via: PrecheckPanelVia, actor: Actor) {
    setPrecheckOpen(true);
    emit({
      scope: 'compile',
      kind: 'info',
      actor,
      message: `pre-compile warnings: ${p.findings.length} for ${p.target}`,
      event: {
        action: 'precheck.panel-shown',
        target: p.target,
        count: p.findings.length,
        via,
      },
    });
  }
  /** Open the panel on request (status-bar chip or Tools menu). */
  const openPrecheck = () => {
    if (precheck) announcePanel(precheck, 'request', 'user');
  };
  const setPrecheckPopup = (on: boolean) => {
    setPrecheckPopupState(on);
    savePrecheckPopup(on);
    emit({
      scope: 'compile',
      kind: 'info',
      actor: 'user',
      message: on ? 'pre-compile warnings popup on' : 'pre-compile warnings popup off',
      event: { action: 'precheck.popup-setting', on },
    });
  };
  const closePrecheck = (dontShowAgain: boolean) => {
    setPrecheckOpen(false);
    emit({
      scope: 'compile',
      kind: 'info',
      actor: 'user',
      message: dontShowAgain
        ? 'pre-compile warnings closed (popup off)'
        : 'pre-compile warnings closed',
      event: { action: 'precheck.panel-dismissed', dontShowAgain },
    });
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
  // project just created or opened by name. It pops no pre-compile warnings
  // and logs as the system, not the user. `project` is passed in because
  // this closure has not seen the new root yet.
  async function warmCompile(mainAbsPath: string, project: SessionRoot, cold = false) {
    const src = sourceFor(mainAbsPath, [project]);
    const usable = src != null && (cold || (await outputsFresh(src.rootId, src.mainRel)));
    if (project.rootId !== workspace.get().project?.rootId) return;
    if (!usable) {
      emit({
        scope: 'compile',
        kind: 'info',
        actor: 'system',
        message: 'preview will build on first Compile (no cached output)',
        event: { action: 'compile.warm-skipped', reason: 'no-cached-output', target: mainAbsPath },
      });
      return;
    }
    emit({
      scope: 'compile',
      kind: 'info',
      actor: 'system',
      message: 'warming preview for ' + mainAbsPath,
      event: { action: 'compile.warm', target: mainAbsPath },
    });
    if (phaseRef.current === 'compiling') wantedRef.current = { target: mainAbsPath, project };
    else await runCompile(mainAbsPath, { skipPersist: true, root: project });
  }

  async function handleCompileFile(path: string) {
    if (!path.endsWith('.tex')) {
      emit({
        scope: 'compile',
        kind: 'error',
        actor: 'user',
        message: 'compile blocked: open a .tex file first',
        event: { action: 'compile.blocked', reason: 'not-a-tex-file', target: path },
      });
      return;
    }
    emit({
      scope: 'compile',
      kind: 'info',
      actor: 'user',
      message: `compiling ${path} directly (one-off, not the main file)`,
      event: { action: 'compile.one-off', target: path },
    });
    await runCompile(path);
  }
  // Mirror compile bus → status bar phase/timer.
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
    compileTimer,
    compiled,
    built,
    progress: progressLabel(progress),
    autoCompile,
    setAutoCompile,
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
