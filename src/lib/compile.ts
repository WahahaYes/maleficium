import { blob, request, subscribe } from './service.tauri';
import type { EventKind } from './generated/events';
import type { CompileLine, Finding, MissingDependency } from './generated/structure';
import type {
  CompileOutcome,
  ExportOutcome,
  Exported,
  JobOutcome,
  JobStarted,
  OutputInfo,
  SessionEvent,
} from './generated/api';
import type { BundleProfile } from './generated/events';

/** A compile that never ran: refused at its start, or with nothing to start. */
export function refusedOutcome(message: string): CompileOutcome {
  return {
    status: 'failed',
    failure: 'engine-error',
    message,
    missing: null,
    diagnostics: [],
    pdfPath: null,
  };
}

/** Whether a compile left its pdf. */
export function compiledOk(o: CompileOutcome): boolean {
  return o.status === 'success' && o.pdfPath !== null;
}

type JobEvent = Extract<SessionEvent, { event: 'job' }>;

/** What a job's follower hears before its outcome. */
export type JobFollow = {
  /** The start's answer: the job and, for a compile, its prechecks. */
  started: (s: JobStarted) => void;
  /** Each line heard after the start. */
  line: (l: CompileLine) => void;
  /** A cancel asked before the start answered stops the job once it has an id. */
  cancelAsked: () => boolean;
};

/**
 * Start a job with `start` and follow it on the session's events to its
 * outcome. Rejects when the start is refused.
 */
async function followJob(start: () => Promise<JobStarted>, on: JobFollow): Promise<JobOutcome> {
  let job: string | null = null;
  const early: JobEvent[] = [];
  let settle: (o: JobOutcome) => void = () => {};
  const done = new Promise<JobOutcome>((resolve) => {
    settle = resolve;
  });
  const take = ({ update }: JobEvent) => {
    if (update.type === 'line') on.line(update);
    else settle(update);
  };
  // Subscribed before the start: a short job can end before it answers.
  const off = await subscribe((e) => {
    if (e.event !== 'job') return;
    if (job === null) early.push(e);
    else if (e.job === job) take(e);
  });
  try {
    const started = await start();
    job = started.job;
    on.started(started);
    for (const e of early) if (e.job === job) take(e);
    if (on.cancelAsked()) {
      await cancelJob(job).catch(() => {
        /* already settled: its outcome is on its way */
      });
    }
    return await done;
  } finally {
    off();
  }
}

/** Compile main_rel and follow its job to its outcome. */
export async function compileJob(
  rootId: string,
  mainRel: string,
  on: JobFollow,
): Promise<CompileOutcome> {
  const o = await followJob(() => request('compileStart', { rootId, mainRel }), on);
  if (o.kind !== 'compile') throw new Error(`job for ${mainRel} is not a compile`);
  return o;
}

/** Start an export job with `start` and follow it to its outcome. */
export async function exportJob(
  start: () => Promise<JobStarted>,
  on: JobFollow,
): Promise<ExportOutcome> {
  const o = await followJob(start, on);
  if (o.kind !== 'export') throw new Error('the job is not an export');
  return o;
}

/** Stop a job, for everyone following it. */
export async function cancelJob(job: string): Promise<void> {
  await request('jobCancel', { job });
}

/** The interactive-widget package the app carries and can add to a project. */
export const INTERACTIVE_PACKAGE = 'maleficium-interactive.sty';

/** Whether a missing file is the package the app can add from its own copy. */
export function canAddPackage(reason: string, file: string | null | undefined): boolean {
  return reason === 'not-in-bundle' && file === INTERACTIVE_PACKAGE;
}

/**
 * Writes the bundled package beside `mainRel` and resolves to its
 * root-relative path; rejects when a file of that name is already there.
 */
export async function addInteractivePackage(rootId: string, mainRel: string): Promise<string> {
  return await request('packageAddInteractive', { rootId, mainRel });
}

/** One sentence naming what a compile lacked and what would fix it. */
export function describeMissing(m: MissingDependency): string {
  const f = m.file ?? 'a file';
  switch (m.reason) {
    case 'not-cached':
      return `${f} is not cached yet and there is no network to fetch it`;
    case 'fetch-failed':
      return `could not download ${f}: check the network connection`;
    case 'not-in-bundle':
      return `${f} is not in the TeX bundle: add it to your project folder next to your main file.`;
    case 'bundle-unreachable':
      return 'the TeX bundle is not cached and cannot be reached';
    case 'bundle-invalid':
      return 'the TeX bundle location is not a bundle';
    case 'cache-empty':
      return 'the first compile needs network: no TeX support files are cached yet';
    case 'bundle-changed':
      return 'the TeX bundle changed upstream: this PDF may not match your sources';
    case 'system-font':
      return `font "${f}" is not installed on this machine`;
    case 'external-tool':
      return f === 'biber'
        ? 'biber is not installed: use \\usepackage[backend=bibtex]{biblatex} to compile without it'
        : `${f} is not installed on this machine`;
    case 'shell-escape-required':
      return `${f} needs shell escape, which compiles never enable`;
  }
}

/** The log line for a compile's missing dependency, or null when it lacked none. */
export function missingLine(
  m: MissingDependency | null,
  ok: boolean,
): { kind: EventKind; message: string } | null {
  if (m === null) return null;
  return {
    kind: m.reason === 'bundle-changed' || !ok ? 'error' : 'warn',
    message: describeMissing(m),
  };
}

/** Whether a failed compile's message already carries the sentence for its missing dependency. */
function logNamesMissing(r: CompileOutcome): boolean {
  return !compiledOk(r) && r.missing !== null && r.message.includes(describeMissing(r.missing));
}

/**
 * The compile status line: the main file a run compiled, or its failure. The
 * sentence for a missing dependency (a drift warning included) leads the line,
 * unless a failed run's log already says it. The pdf path is app-internal, so
 * it stays out of the line (see `compileLogTitle`); the event log still
 * records it.
 */
export function compileLogText(r: CompileOutcome, mainRel?: string | null): string {
  const body = compiledOk(r) ? (mainRel ? 'compiled ' + mainRel : 'compiled') : r.message;
  if (!r.missing || logNamesMissing(r)) return body;
  return `${describeMissing(r.missing)}\n${body}`;
}

/**
 * The message of a failed compile's finish row: its message, or a short line
 * when that is the sentence the `compile.missing` row above it already shows.
 */
export function failureLine(r: CompileOutcome): string {
  return logNamesMissing(r) ? 'compile failed' : r.message;
}

/** The latest successful run: its status line and the pdf it wrote. */
export type CompiledOutput = { text: string; pdfUrl: string };

/** The tooltip for a status line: the pdf path while it shows that run's line. */
export function compileLogTitle(log: string, out: CompiledOutput | null): string | undefined {
  return out && log === out.text ? out.pdfUrl : undefined;
}

/** What the last compile of mainRel left: its pdf's stamp, or null before any. */
export async function outputInfo(rootId: string, mainRel: string): Promise<OutputInfo> {
  return await request('outputInfo', { rootId, mainRel, logTail: null });
}

/** main_rel's compiled pdf; rejects before any compile left one. */
export async function outputPdfBytes(rootId: string, mainRel: string): Promise<Uint8Array> {
  return await blob('outputPdfBytes', { rootId, mainRel });
}

/**
 * Copy the compiled pdf to `dest` (absolute, outside the project). This and
 * the other exports are refused where something is, unless `overwrite`.
 */
export async function exportPdf(
  rootId: string,
  mainRel: string,
  dest: string,
  overwrite: boolean,
): Promise<Exported> {
  return await request('exportPdf', { rootId, mainRel, dest, overwrite });
}

/** Zip the project's sources to `dest` (absolute, outside the project). */
export async function exportZip(
  rootId: string,
  dest: string,
  overwrite: boolean,
): Promise<Exported> {
  return await request('exportZip', { rootId, dest, overwrite });
}

/**
 * Start writing main_rel's paper bundle to `dest` (absolute, outside the
 * project): a folder for `folder`, one file for `single-file`.
 */
export async function exportBundle(
  rootId: string,
  mainRel: string,
  dest: string,
  profile: BundleProfile,
  overwrite: boolean,
): Promise<JobStarted> {
  return await request('exportBundle', { rootId, mainRel, dest, profile, overwrite });
}

/**
 * Start exporting the single-file bundle of main_rel's last compile to the
 * app's scratch folder for this project, then opening it in the OS default
 * browser. The previous preview is replaced.
 */
export async function exportPreview(rootId: string, mainRel: string): Promise<JobStarted> {
  return await request('exportPreview', { rootId, mainRel, open: true });
}

/** Whether a previous compile left a pdf. Never throws. */
export async function outputsFresh(rootId: string, mainRel: string): Promise<boolean> {
  try {
    return (await outputInfo(rootId, mainRel)).fresh;
  } catch {
    // Main file no longer resolvable: nothing to warm, the next Compile reports why.
    return false;
  }
}

export type CleanResult = { ok: boolean; removed: number; error: string | null };

/** Remove the main file's build artifacts. Sources are never touched. */
export async function outputsClean(rootId: string, mainRel: string): Promise<CleanResult> {
  try {
    const removed = await request('outputsClean', { rootId, mainRel });
    return { ok: true, removed, error: null };
  } catch (e) {
    return { ok: false, removed: 0, error: String(e) };
  }
}

/** One sentence for a pre-compile finding, with where the document asks. */
export function describeFinding(f: Finding): string {
  const at = `${f.path}:${f.line}`;
  switch (f.kind) {
    case 'not-in-bundle':
      return `${f.name} is not in the TeX bundle: add it to your project folder next to your main file (${at}).`;
    case 'external-tool':
      return (
        `${at} needs ${f.name}, a program outside the TeX bundle` +
        (f.suggestion ? `: ${f.suggestion}` : '')
      );
    case 'shell-escape':
      return `${f.name} needs shell escape, which compiles never enable (${at})`;
    case 'system-font':
      return `font "${f.name}" is not installed on this machine (${at})`;
  }
}
