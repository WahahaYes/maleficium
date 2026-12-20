import { cancelCompileRun, runCompileTex, subscribeCompileLines } from './compile.tauri';
import { blob, request } from './core-request.tauri';
import type { BusEvent, CompileFailure, CompileLine, EventKind } from './generated/events';
import type { Diagnostic, Finding, MissingDependency } from './generated/structure';
import type { ExportOutcome, Exported, JobStarted, OutputStamp } from './generated/api';
import type { BundleProfile } from './generated/events';

/**
 * Compile backend contract, addressed by session root and the main file's
 * root-relative path. The backend owns where outputs live: callers never
 * name or derive the outdir.
 *
 * `ok:true` → `pdfUrl` locates the pdf (desktop: an absolute path; hosted:
 * an opaque URL), `log` is empty. `ok:false` → `pdfUrl` is null, `log` is
 * the error message, `failure` says why. `missing` names the dependency the
 * run lacked (beside a pdf only when the pinned bundle changed). Engine
 * lines stream via `compile-line` during the run.
 */
export type CompileResult = {
  ok: boolean;
  pdfUrl: string | null;
  log: string;
  failure: CompileFailure | null;
  missing: MissingDependency | null;
  /** `runtime.approval-required` events for the bus: custom runtimes awaiting the user. */
  approvals: BusEvent[];
};

export function onCompileLine(cb: (line: CompileLine) => void): Promise<() => void> {
  return subscribeCompileLines(cb);
}

export async function compileTex(rootId: string, mainRel: string): Promise<CompileResult> {
  try {
    const r = await runCompileTex(rootId, mainRel);
    return {
      ok: r.pdfUrl != null,
      pdfUrl: r.pdfUrl,
      log: r.message,
      failure: r.failure,
      missing: r.missing,
      approvals: r.approvals,
    };
  } catch (e) {
    // Refused before the engine ran (target outside the root) or cancelled.
    return {
      ok: false,
      pdfUrl: null,
      log: String(e),
      failure: 'engine-error',
      missing: null,
      approvals: [],
    };
  }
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

/** Whether a failed compile's log already carries the sentence for its missing dependency. */
function logNamesMissing(r: CompileResult): boolean {
  return !r.ok && r.missing !== null && r.log.includes(describeMissing(r.missing));
}

/**
 * The compile status line: the main file a run compiled, or its failure. The
 * sentence for a missing dependency (a drift warning included) leads the line,
 * unless a failed run's log already says it. The pdf path is app-internal, so
 * it stays out of the line (see `compileLogTitle`); the event log still
 * records it.
 */
export function compileLogText(r: CompileResult, mainRel?: string | null): string {
  const body = r.ok ? (mainRel ? 'compiled ' + mainRel : 'compiled') : r.log;
  if (!r.missing || logNamesMissing(r)) return body;
  return `${describeMissing(r.missing)}\n${body}`;
}

/**
 * The message of a failed compile's finish row: the log, or a short line when
 * the log is the sentence the `compile.missing` row above it already shows.
 */
export function failureLine(r: CompileResult): string {
  return logNamesMissing(r) ? 'compile failed' : r.log;
}

/** The latest successful run: its status line and the pdf it wrote. */
export type CompiledOutput = { text: string; pdfUrl: string };

/** The tooltip for a status line: the pdf path while it shows that run's line. */
export function compileLogTitle(log: string, out: CompiledOutput | null): string | undefined {
  return out && log === out.text ? out.pdfUrl : undefined;
}

export async function cancelCompile(): Promise<string> {
  return await cancelCompileRun();
}

/**
 * The last compile's problems from the core: the engine's errors plus TeX's
 * warnings (undefined references and citations, duplicate labels), the same
 * records the MCP diagnostics tool returns. Null when no log was kept.
 */
export async function compileDiagnostics(
  rootId: string,
  mainRel: string,
): Promise<Diagnostic[] | null> {
  try {
    return await request('compileDiagnostics', { rootId, mainRel });
  } catch {
    // No log kept for this main file yet: no diagnostics to show.
    return null;
  }
}

/** Stamp of the main file's pdf, or null before any compile. */
export async function outputStamp(rootId: string, mainRel: string): Promise<OutputStamp | null> {
  return await request('outputStamp', { rootId, mainRel });
}

/** main_rel's compiled pdf; rejects before any compile left one. */
export async function outputPdfBytes(rootId: string, mainRel: string): Promise<Uint8Array> {
  return await blob('outputPdfBytes', { rootId, mainRel });
}

/** Copy the compiled pdf to `dest` (absolute, outside the project). */
export async function exportPdf(rootId: string, mainRel: string, dest: string): Promise<Exported> {
  return await request('exportPdf', { rootId, mainRel, dest });
}

/** Zip the project's sources to `dest` (absolute, outside the project). */
export async function exportZip(rootId: string, dest: string): Promise<Exported> {
  return await request('exportZip', { rootId, dest });
}

/**
 * Start writing main_rel's paper bundle to `dest` (absolute, outside the
 * project): a folder for `folder`, one file for `single-file`. The core
 * refuses remote assets it cannot hash locally.
 */
export async function exportBundle(
  rootId: string,
  mainRel: string,
  dest: string,
  profile: BundleProfile,
  sizeCapBytes: number | null = null,
): Promise<JobStarted> {
  return await request('exportBundle', { rootId, mainRel, dest, profile, sizeCapBytes });
}

/**
 * Start exporting the single-file bundle of main_rel's last compile to the
 * app's scratch folder for this project, then opening it in the OS default
 * browser. The previous preview is replaced.
 */
export async function exportPreview(rootId: string, mainRel: string): Promise<JobStarted> {
  return await request('exportPreview', { rootId, mainRel, open: true });
}

/** Wait for export job `job` to finish: how it ended. */
export async function exportOutcome(job: string): Promise<ExportOutcome> {
  for (;;) {
    const { outcome } = await request('jobPoll', { job, waitMs: 60_000, tail: 0 });
    if (outcome?.kind === 'export') return outcome;
    if (outcome) throw new Error(`job ${job} is not an export`);
  }
}

/** Stop export job `job`: it ends cancelled and writes nothing. */
export async function exportCancel(job: string): Promise<void> {
  await request('jobCancel', { job });
}

/** Whether a previous compile left a pdf. Never throws. */
export async function outputsFresh(rootId: string, mainRel: string): Promise<boolean> {
  try {
    return await request('outputsFresh', { rootId, mainRel });
  } catch {
    // Main file no longer resolvable: nothing to warm, the next Compile reports why.
    return false;
  }
}

export type CleanResult = { ok: boolean; removed: number; error: string | null };

/** Remove the main file's build artifacts. Sources are never touched. */
export async function cleanOutputs(rootId: string, mainRel: string): Promise<CleanResult> {
  try {
    const removed = await request('cleanOutputs', { rootId, mainRel });
    return { ok: true, removed, error: null };
  } catch (e) {
    return { ok: false, removed: 0, error: String(e) };
  }
}

/**
 * Dependency findings over the saved document, before compiling: every
 * package the bundle and project lack (all at once), biber, shell escape,
 * missing fonts. Rejects when the checks cannot run.
 */
export async function precompileChecks(rootId: string, mainRel: string): Promise<Finding[]> {
  const r = await request('precompileChecks', { rootId, mainRel });
  return r.findings;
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
