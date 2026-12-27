import { blob, request, subscribe } from './service.tauri';
import type {
  BundleProfile,
  CompileOutcome,
  ExportAnswer,
  ExportOutcome,
  Exported,
  JobOutcome,
  JobStarted,
} from './generated/api';

/** Start an export job with `start`, tell its id, and follow it to its outcome. */
export async function exportJob(
  start: () => Promise<JobStarted>,
  started: (job: string) => void,
): Promise<ExportOutcome> {
  const ended = new Map<string, JobOutcome>();
  let look = () => {};
  // Subscribed before the start: a short job can end before it answers.
  const off = await subscribe((e) => {
    if (e.event !== 'job' || e.job.state.type !== 'ended') return;
    ended.set(e.job.id, e.job.state.outcome);
    look();
  });
  try {
    const { job } = await start();
    started(job);
    for (;;) {
      const outcome = ended.get(job);
      if (outcome?.kind === 'export') return outcome;
      await new Promise<void>((resolve) => (look = resolve));
    }
  } finally {
    off();
  }
}

/** Stop a job, for everyone following it. */
export async function cancelJob(job: string): Promise<void> {
  await request('jobCancel', { job });
}

/** The interactive-widget package the app carries and can add to a project. */
export const INTERACTIVE_PACKAGE = 'maleficium-interactive.sty';

/** Whether a missing file is the package the app can add from its own copy. */
export function canAddPackage(reason: string, file: string): boolean {
  return reason === 'not-in-bundle' && file === INTERACTIVE_PACKAGE;
}

/**
 * Writes the bundled package beside `mainRel` and resolves to its
 * root-relative path; rejects when a file of that name is already there.
 */
export async function addInteractivePackage(rootId: string, mainRel: string): Promise<string> {
  return await request('packageAddInteractive', { rootId, mainRel });
}

/** How a compile of `main` ended, in words. The pdf path is app-internal, so it stays out. */
export function compileLogText(r: CompileOutcome, main: string): string {
  if (r.status === 'success') return 'compiled ' + main;
  return r.failure === 'spawn-failed' ? r.message + ' (engine sidecar failed to start)' : r.message;
}

/** main_rel's compiled pdf; rejects before any compile left one. */
export async function outputPdfBytes(rootId: string, mainRel: string): Promise<Uint8Array> {
  return await blob('outputPdfBytes', { rootId, mainRel });
}

/**
 * Copy the compiled pdf to `dest` (absolute, outside the project). This and
 * the other exports write nothing where something is, and answer its path as
 * `taken`, unless `overwrite`.
 */
export async function exportPdf(
  rootId: string,
  mainRel: string,
  dest: string,
  overwrite: boolean,
): Promise<ExportAnswer<Exported>> {
  return await request('exportPdf', { rootId, mainRel, dest, overwrite });
}

/** Zip the project's sources to `dest` (absolute, outside the project). */
export async function exportZip(
  rootId: string,
  dest: string,
  overwrite: boolean,
): Promise<ExportAnswer<Exported>> {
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
): Promise<ExportAnswer<JobStarted>> {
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
    return (await request('outputInfo', { rootId, mainRel, logTail: null })).stamp !== null;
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
