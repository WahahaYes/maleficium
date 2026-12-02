// useCompileRunner.ts — the compile flow and its status.
//
// One run at a time: `phaseRef` gates reentrancy and leads `compilePhase` by
// a tick, so a second trigger is rejected before React re-renders. Dirty
// buffers are persisted before the engine reads the tree, and a run that
// does not own its target aborts rather than clobbering another buffer.

import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import {
  cancelCompile,
  compileLogText,
  failureLine,
  type CompiledOutput,
  compileTex,
  describeFinding,
  compileDiagnostics,
  missingLine,
  precompileChecks,
  offlineBadge,
  offlineReadiness,
  readinessLine,
  type OfflineBadge,
  outputsFresh,
  type CompileResult,
} from '../lib/compile';
import { emit, errorText } from '../lib/events';
import { detach, forwardCompileLines, startFrameProbe, startHeartbeat } from '../lib/compileRun';
import { foldProgress, IDLE_PROGRESS, progressLabel } from '../lib/compileProgress';
import { INITIAL_AUTO, parseAutoCompile, stepAuto, type AutoInput } from '../lib/autoCompile';
import { DEVICE_PREF_KEYS, store } from '../lib/app-store';
import { transport } from '../lib/event-transport';
import type { Actor, PrecheckPanelVia } from '../lib/generated/events';
import type { Finding } from '../lib/generated/structure';
import { findingsKey, loadPrecheckPopup, savePrecheckPopup, shouldPop } from '../lib/precheckPanel';
import { saveTex } from '../lib/files';
import { structure } from '../lib/structure';
import { emitPdf, sourceFor, type SessionRoot } from '../lib/preview-bus';
import { hasDir, joinPath, relUnder } from '../lib/paths';
import { activeText, workspace } from '../lib/workspace';
import { useWorkspace } from './useWorkspace';

/** The compile lifecycle. `phaseRef` leads this state by a tick. */
export type CompilePhase = 'idle' | 'compiling' | 'success' | 'failure';

/** The latest run's pre-compile findings; `path`s are relative to `rootPath`. */
export interface PrecheckFindings {
  target: string;
  rootPath: string;
  findings: Finding[];
}

export interface UseCompileRunnerDeps {
  mainFile: string | null;
  setMainFileState: (v: string | null) => void;
  mainDir: string;
  workdirHint: string;
  /** The untitled scratch root; null until its grant resolves. */
  scratch: SessionRoot | null;
  setLogCollapsed: (v: boolean) => void;
}

export function useCompileRunner(deps: UseCompileRunnerDeps) {
  const { mainFile, setMainFileState, mainDir, workdirHint, scratch, setLogCollapsed } = deps;

  const root = useWorkspace((s) => s.project?.root ?? null);
  const projectId = useWorkspace((s) => s.project?.rootId ?? null);

  const [compilePhase, setCompilePhase] = useState<CompilePhase>('idle');
  const [compileTimer, setCompileTimer] = useState(0);
  const [compileStart, setCompileStart] = useState<number | null>(null);
  const [offline, setOffline] = useState<OfflineBadge | null>(null);
  /** The latest successful run's line and pdf, for the status tooltip. */
  const [compiled, setCompiled] = useState<CompiledOutput | null>(null);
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

  /** Read the project's offline readiness onto the bus and the badge. */
  const refreshReadiness = (p: SessionRoot): Promise<void> =>
    offlineReadiness(p.rootId).then(
      (r) => {
        const badge = offlineBadge(r);
        setOffline(badge);
        const line = readinessLine(r);
        emit({
          scope: 'compile',
          kind: line.kind,
          actor: 'system',
          message: line.message,
          event: { action: 'offline.readiness', root: p.path, state: r.state, needs: r.needs },
        });
      },
      (e: unknown) => {
        setOffline(null);
        emit({
          scope: 'compile',
          kind: 'warn',
          actor: 'system',
          message: 'offline readiness unavailable: ' + errorText(e),
          event: { action: 'offline.readiness-failed', root: p.path, error: errorText(e) },
        });
      },
    );
  useEffect(() => {
    if (root && projectId) void refreshReadiness({ rootId: projectId, path: root });
  }, [root, projectId]);

  useEffect(() => {
    const h = () => {
      cancelCompile().catch(() => {
        /* exiting — nothing to report */
      });
    };
    window.addEventListener('beforeunload', h);
    return () => window.removeEventListener('beforeunload', h);
  }, []);
  /**
   * The run's problems onto the bus, root-relative to its root: the core's
   * diagnostics (engine errors plus TeX's warnings, as agents see them over
   * MCP) for a target in a session root, else the run's own output parsed.
   */
  const publishProblems = async (
    runLog: string,
    base: string,
    src: { rootId: string; rootPath: string; mainRel: string } | null,
    actor: Actor,
    projectRoot: string | null,
  ) => {
    try {
      const kept = src ? await compileDiagnostics(src.rootId, src.mainRel) : null;
      const entries =
        kept ??
        (await structure().diagnostics(
          runLog,
          src?.rootPath ?? (projectRoot || workdirHint),
          base,
        ));
      for (const d of entries.slice(0, 100)) {
        emit({
          scope: 'compile',
          kind: d.external || d.severity === 'warning' ? 'warn' : 'error',
          actor,
          message: `${d.path ?? '(outside project)'}:${d.line} ${d.message}`,
          event: { action: 'compile.problem', rootId: src?.rootId ?? null, ...d },
        });
      }
    } catch {
      /* parse never blocks the stream */
    }
  };

  /** Granted roots a target may sit in: the run's project and scratch. */
  function sessionRoots(project: SessionRoot | null): SessionRoot[] {
    return [...(project ? [project] : []), ...(scratch ? [scratch] : [])];
  }

  async function compile(popup = true) {
    const fileName = workspace.get().active.path;
    await runCompile(mainFile ?? (hasDir(fileName) ? fileName : null), { popup });
  }

  // Every compile goes through here. Only warm-open sets `skipPersist` (the
  // target was just read from disk). A call while one is running returns
  // false, so warm-open and a double Ctrl+R never start two engines; the
  // gate is a ref so two calls in the same tick still collapse.
  const phaseRef = useRef<CompilePhase>('idle');
  async function runCompile(
    target: string | null,
    opts?: { skipPersist?: boolean; root?: SessionRoot; networked?: boolean; popup?: boolean },
  ): Promise<boolean> {
    if (phaseRef.current === 'compiling') return false;
    phaseRef.current = 'compiling';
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
    const { buffers } = doc;
    const fileName = doc.active.path;
    const tex = activeText(doc);
    if (doc.active.kind !== 'text') {
      emit({
        scope: 'compile',
        kind: 'error',
        actor,
        message: 'compile blocked: open a .tex file first',
        event: {
          action: 'compile.blocked',
          reason: doc.active.kind === 'large' ? 'large-placeholder' : 'non-text-selection',
        },
      });
      finish('failure');
      workspace.setStatus('compile blocked: open a .tex file first');
      return false;
    }
    emitProgress({
      scope: 'compile',
      kind: 'progress',
      actor,
      message: 'compiling ' + (target ?? fileName),
      event: { action: 'compile.start', target: target ?? fileName },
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
    // Write-then-compile: the engine reads from disk, so persist first.
    let workdir: string;
    const unlisten = await forwardCompileLines(actor, emitProgress);
    const stopHeartbeat = startHeartbeat(actor, target ?? fileName, t0);
    const stopProbe = startFrameProbe();
    // Persist before compile: every dirty buffer goes to its own file, so
    // \input parts compile from disk. A target with no buffer compiles
    // from disk as-is — the visible editor may show a different file
    // whose bytes must never land here. Only a relative visible file
    // (untitled flow) is written to the target; it lives nowhere else.
    // Warm skips persist entirely (disk is fresh, warm never writes).
    const skipPersist = opts?.skipPersist === true;
    try {
      if (target && hasDir(target)) {
        if (!skipPersist) {
          // Persist ALL dirty buffers so \input parts compile from disk.
          const saved: string[] = [];
          for (const [p, buf] of buffers) {
            // The untitled document has no file of its own to save to.
            if (buf.dirty && hasDir(p)) {
              try {
                await saveTex(p, buf.value, buf.disk);
                saved.push(p);
              } catch {
                /* keep dirty, reported at finish */
              }
            }
          }
          for (const p of saved) workspace.markSaved(p);
          // A visible file with no buffer is the untitled flow: its text
          // lives nowhere else, so it goes to the target. Any other
          // visible file was persisted above to its own path.
          if (!buffers.has(target) && !hasDir(fileName)) {
            await saveTex(target, tex);
          }
        }
      } else {
        if (!scratch) throw new Error('scratch root unavailable');
        workdir = scratch.path;
        const t2 = joinPath(workdir, fileName);
        await saveTex(t2, tex);
        setMainFileState(t2);
      }
    } catch (e) {
      finish('failure');
      setCompileStart(null);
      stopProbe();
      emit({
        scope: 'compile',
        kind: 'error',
        actor,
        message: 'save failed: ' + errorText(e),
        event: { action: 'compile.persist-failed', target, error: errorText(e) },
      });
      stopHeartbeat();
      detach(unlisten);
      return false;
    }
    const activeTarget = target ?? (hasDir(fileName) ? fileName : joinPath(workdir!, fileName));
    // The backend compiles by session root: a target outside every granted
    // root fails here, never reaching the engine.
    const src = sourceFor(activeTarget, sessionRoots(project));
    // Pre-compile checks list every dependency problem at once; the compile
    // itself stops at the first. They inform, never block.
    if (src) {
      try {
        const findings = await precompileChecks(src.rootId, src.mainRel);
        for (const f of findings) {
          emit({
            scope: 'compile',
            kind: 'warn',
            actor,
            message: describeFinding(f),
            event: { action: 'compile.precheck', target: activeTarget, ...f },
          });
        }
        showFindings(
          { target: activeTarget, rootPath: src.rootPath, findings },
          opts?.popup ?? !opts?.skipPersist,
          actor,
        );
      } catch (e) {
        setPrecheck(null);
        emit({
          scope: 'compile',
          kind: 'warn',
          actor,
          message: 'pre-compile checks unavailable: ' + errorText(e),
          event: {
            action: 'compile.precheck-failed',
            target: activeTarget,
            error: errorText(e),
          },
        });
      }
    }
    const r: CompileResult = src
      ? await compileTex(src.rootId, src.mainRel, opts?.networked === true)
      : {
          ok: false,
          pdfUrl: null,
          log: 'compile target is outside the project: ' + activeTarget,
          failure: 'engine-error',
          missing: null,
          approvals: [],
        };
    const logText = compileLogText(r, src?.mainRel);
    workspace.setStatus(logText);
    setCompiled(r.ok && r.pdfUrl ? { text: logText, pdfUrl: String(r.pdfUrl) } : null);
    if (r.missing) {
      const m = r.missing;
      const line = missingLine(m, r.ok)!;
      emit({
        scope: 'compile',
        kind: line.kind,
        actor,
        message: line.message,
        event: {
          action: 'compile.missing',
          target: activeTarget,
          file: m.file ?? null,
          reason: m.reason,
        },
      });
    }
    // The widgets this compile found waiting for the user reach the bus, where
    // the approval prompt queue picks them up.
    for (const e of r.approvals) emit(e);
    if (r.ok && r.pdfUrl) {
      finish('success');
      setCompileStart(null);
      setLogCollapsed(false);
      emit({
        scope: 'compile',
        kind: 'success',
        actor,
        message: 'compiled ' + String(r.pdfUrl),
        event: {
          action: 'compile.finish',
          ok: true,
          target: activeTarget,
          pdfUrl: String(r.pdfUrl),
          ms: elapsedMs(),
        },
      });
      emitPdf({ url: r.pdfUrl, source: src, revision: null });
      await publishProblems(r.log, mainDir, src, actor, doc.project?.root ?? null);
      emit({
        scope: 'preview',
        kind: 'success',
        actor,
        message: 'preview ' + String(r.pdfUrl),
        event: { action: 'preview.update', pdfUrl: String(r.pdfUrl) },
      });
    } else if (!r.ok) {
      const spawnFailed = r.failure === 'spawn-failed';
      finish('failure');
      setCompileStart(null);
      setLogCollapsed(false);
      if (spawnFailed) workspace.setStatus(r.log + ' (engine sidecar failed to start)');
      emit({
        scope: 'compile',
        kind: 'error',
        actor,
        message: failureLine(r).slice(0, 300),
        event: {
          action: 'compile.finish',
          ok: false,
          target: activeTarget,
          reason: spawnFailed ? 'spawn-failed' : (r.failure ?? 'engine-error'),
          ms: elapsedMs(),
        },
      });
      await publishProblems(r.log, mainDir, src, actor, doc.project?.root ?? null);
    }
    stopHeartbeat();
    detach(unlisten);
    const maxGap = stopProbe();
    emit({
      scope: 'compile',
      kind: 'info',
      actor: 'system',
      message: `main-thread max frame ${maxGap}ms during compile`,
      event: { action: 'compile.frame-probe', maxFrameMs: maxGap },
    });
    if (src && src.rootId === project?.rootId) {
      await refreshReadiness({ rootId: src.rootId, path: src.rootPath });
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
      if (mainFile && hasDir(mainFile) && project && relUnder(project.root, mainFile) === null) {
        return;
      }
      const saved = savePathRef.current;
      if (saved && !buffers.has(saved)) return;
      const target = mainFile ?? active.path;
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

  /** One networked compile of the main file, proven offline right after. */
  async function makeOffline() {
    const fileName = workspace.get().active.path;
    await runCompile(mainFile ?? (hasDir(fileName) ? fileName : null), { networked: true });
  }

  // Background compile after an open. Without fresh cached output it skips
  // (a cold build waits for the user's Ctrl+R) unless `cold` is set: a
  // project just created or opened by name. It pops no pre-compile warnings
  // and logs as the system, not the user. `project` is passed in because
  // this closure has not seen the new root yet.
  async function warmCompile(mainAbsPath: string, project: SessionRoot, cold = false) {
    const src = sourceFor(mainAbsPath, [project]);
    const usable = src != null && (cold || (await outputsFresh(src.rootId, src.mainRel)));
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
    await runCompile(mainAbsPath, { skipPersist: true, root: project });
    // Not owned (user raced us) → their stream wins; nothing to report.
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
    compilePhase,
    compileTimer,
    // Readiness is a project's: with none open there is no badge.
    offline: root && projectId ? offline : null,
    compiled,
    progress: progressLabel(progress),
    autoCompile,
    setAutoCompile,
    makeOffline,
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
