import { openPreview } from './compile.tauri';
import { blob, request, subscribe } from './core-request.tauri';
import type { CompileLine, EventKind } from './generated/events';
import type { Finding, MissingDependency } from './generated/structure';
import type {
  BundleExported,
  CompileOutcome,
  Exported,
  JobStarted,
  OutputStamp,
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
    papers: { approvals: [], postersFailed: [] },
  };
}

/** Whether a compile left its pdf. */
export function compiledOk(o: CompileOutcome): boolean {
  return o.status === 'success' && o.pdfPath !== null;
}

/**
 * Compile main_rel and follow its job on the session's events to its
 * outcome: `started` gets the start's answer (the job and the prechecks),
 * `line` each line heard after. A cancel asked before the start answered
 * (`cancelAsked`) stops the job once it has an id. Rejects when the start
 * is refused.
 */
export async function compileJob(
  rootId: string,
  mainRel: string,
  on: {
    started: (s: JobStarted) => void;
    line: (l: CompileLine) => void;
    cancelAsked: () => boolean;
  },
): Promise<CompileOutcome> {
  let job: string | null = null;
  const early: SessionEvent[] = [];
  let settle: (o: CompileOutcome) => void = () => {};
  const done = new Promise<CompileOutcome>((resolve) => {
    settle = resolve;
  });
  const take = ({ update }: SessionEvent) => {
    if (update.type === 'line') on.line(update);
    else settle(update);
  };
  // Subscribed before the start: a short job can end before it answers.
  const off = await subscribe((e) => {
    if (job === null) early.push(e);
    else if (e.job === job) take(e);
  });
  try {
    const started = await request('compileStart', { rootId, mainRel });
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

/** Stop a compile job, for everyone following it. */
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
 * Write main_rel's paper bundle to `dest` (absolute, outside the project):
 * a folder for `folder`, one file for `single-file`. The core refuses
 * remote assets it cannot hash locally.
 */
export async function exportBundle(
  rootId: string,
  mainRel: string,
  dest: string,
  profile: BundleProfile,
  sizeCapBytes: number | null = null,
): Promise<BundleExported> {
  return await request('exportBundle', { rootId, mainRel, dest, profile, sizeCapBytes });
}

/** Stop a running bundle export: it fails as cancelled and writes nothing. */
export async function exportCancel(): Promise<string> {
  return await request('exportCancel', {});
}

/**
 * Export the single-file bundle of main_rel's last compile to the app's
 * scratch folder for this project and open it in the OS default browser.
 * Desktop only; the previous preview is replaced.
 */
export async function previewInBrowser(rootId: string, mainRel: string): Promise<BundleExported> {
  return await openPreview(rootId, mainRel);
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
