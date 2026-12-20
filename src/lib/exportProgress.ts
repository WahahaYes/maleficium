// exportProgress.ts — the state of a running paper export job, for its
// Cancel button. A cancelled export ends cancelled and writes nothing.

export type ExportRun = {
  /** What is being made, e.g. `single-file bundle` or `browser preview`. */
  label: string;
  /** The export job, to cancel. */
  job: string;
  /** Cancel was asked and the export has not yet stopped. */
  cancelling: boolean;
};

export function startRun(label: string, job: string): ExportRun {
  return { label, job, cancelling: false };
}

/** The run after Cancel was pressed; a finished run (null) stays finished. */
export function cancelRun(run: ExportRun | null): ExportRun | null {
  return run ? { ...run, cancelling: true } : null;
}

/** Cancel can be pressed once per run. */
export function canCancel(run: ExportRun | null): run is ExportRun {
  return run != null && !run.cancelling;
}

export function statusText(run: ExportRun): string {
  return run.cancelling ? `Cancelling the ${run.label} export...` : `Exporting the ${run.label}...`;
}
