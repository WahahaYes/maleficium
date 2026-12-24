// useExport.ts — export the shown pdf, or the project's sources as a zip, to
// a place the user picks outside the project.

import { useState } from 'react';
import { dialog } from '../lib/fs-provider';
import {
  cancelJob,
  exportBundle,
  exportJob,
  exportPdf,
  exportPreview,
  exportZip,
} from '../lib/compile';
import { errorText } from '../lib/errorText';
import { emit } from '../lib/events';
import type { BundleProfile, ExportKind } from '../lib/generated/events';
import {
  PASS_OVERWRITE,
  type Exported,
  type ExportOutcome,
  type JobStarted,
} from '../lib/generated/api';
import type { PreviewSource, SessionRoot } from '../lib/preview-bus';
import { makeReport, type BundleReport } from '../lib/bundleReport';
import { baseName, joinPath, withExtension } from '../lib/paths';
import { cancelRun, canCancel, startRun, type ExportRun } from '../lib/exportProgress';

/** The last path segment without a `.tex` suffix, for default file names. */
function stem(path: string): string {
  const base = baseName(path);
  return base.endsWith('.tex') ? base.slice(0, -4) : base;
}

/** Where an export goes. */
type Dest = {
  dest: string;
  /** The system's dialog asked before it gave a name that is taken. */
  asked: boolean;
};

/** Pick a file named `stem.ext`, or null. */
async function pickFile(
  title: string,
  stem: string,
  type: string,
  ext: string,
): Promise<Dest | null> {
  const picked = await dialog().saveFile({
    title,
    defaultPath: `${stem}.${ext}`,
    filters: [{ name: type, extensions: [ext] }],
  });
  if (!picked) return null;
  const dest = withExtension(picked, ext);
  return { dest, asked: dest === picked };
}

/** Pick the folder that `name` goes in, or null. */
async function pickFolder(title: string, name: string): Promise<Dest | null> {
  const parent = await dialog().openDirectory({ title });
  return parent ? { dest: joinPath(parent, name), asked: false } : null;
}

/** The user chose to keep what is at the destination. */
class Kept extends Error {}

/**
 * Export to `dest`. What is there is replaced once the user has said so: in
 * the save dialog (`asked`), or here when the service finds it there. Rejects
 * with `Kept` when they do not.
 */
async function writeTo<T>(
  { dest, asked }: Dest,
  write: (overwrite: boolean) => Promise<T>,
): Promise<T> {
  try {
    return await write(asked);
  } catch (err) {
    if (!String(err).endsWith(PASS_OVERWRITE)) throw err;
  }
  const replace = await dialog().confirm({
    title: 'Replace Export',
    message: `${dest} already exists. Replacing it deletes what it holds now.`,
    okLabel: 'Replace',
  });
  if (!replace) throw new Kept();
  return await write(true);
}

export function useExport(deps: { pdf: PreviewSource | null; project: SessionRoot | null }) {
  const [bundleReport, setBundleReport] = useState<BundleReport | null>(null);
  const [run, setRun] = useState<ExportRun | null>(null);

  async function cancelExport() {
    if (!canCancel(run)) return;
    setRun(cancelRun);
    try {
      await cancelJob(run.job);
    } catch {
      // The job already finished: its own outcome stands.
    }
  }

  /** Run one export job under the progress bar: how it ended, or null when the user kept what was there. */
  async function runJob(
    label: string,
    start: () => Promise<JobStarted>,
  ): Promise<ExportOutcome | null> {
    try {
      return await exportJob(start, {
        started: ({ job }) => setRun(startRun(label, job)),
        line: () => {},
        // Cancel shows only once the job has started.
        cancelAsked: () => false,
      });
    } catch (err) {
      if (err instanceof Kept) return null;
      return { status: 'failed', message: errorText(err, 300), exported: null };
    } finally {
      setRun(null);
    }
  }
  const report = (kind: ExportKind, r: Promise<Exported>) =>
    r.then(
      (e) =>
        emit({
          scope: 'app',
          kind: e.warning ? 'warn' : 'success',
          actor: 'user',
          message:
            `exported ${kind} to ${e.path} (${e.bytes} bytes)` +
            (e.warning ? `: ${e.warning}` : ''),
          event: { action: 'export.done', kind, path: e.path, bytes: e.bytes },
        }),
      (err: unknown) => {
        if (err instanceof Kept) return;
        emit({
          scope: 'app',
          kind: 'error',
          actor: 'user',
          message: `export ${kind} failed: ` + errorText(err),
          event: { action: 'export.failed', kind, error: errorText(err) },
        });
      },
    );

  async function exportPdfAs() {
    const src = deps.pdf;
    if (!src) {
      await report('pdf', Promise.reject(new Error('no compiled pdf to export: compile first')));
      return;
    }
    const to = await pickFile('Export PDF', stem(src.mainRel), 'PDF', 'pdf');
    if (!to) return;
    const write = (overwrite: boolean) => exportPdf(src.rootId, src.mainRel, to.dest, overwrite);
    await report('pdf', writeTo(to, write));
  }

  async function exportZipAs() {
    const p = deps.project;
    if (!p) {
      await report('zip', Promise.reject(new Error('open a project to export it')));
      return;
    }
    const to = await pickFile('Export Project as Zip', stem(p.path), 'Zip archive', 'zip');
    if (!to) return;
    await report(
      'zip',
      writeTo(to, (overwrite) => exportZip(p.rootId, to.dest, overwrite)),
    );
  }

  /** A bundle or preview that wrote nothing: `label` names it in the message. */
  const failed = (main: string, profile: BundleProfile, label: string, error: string) =>
    emit({
      scope: 'app',
      kind: 'error',
      actor: 'user',
      message: `${label} failed: ${error}`.slice(0, 240),
      event: { action: 'bundle.failed', main, profile, error: error.slice(0, 300) },
    });

  /** A bundle or preview cancelled or superseded: `reason` is the outcome's message. */
  const cancelled = (main: string, profile: BundleProfile, label: string, reason: string) =>
    emit({
      scope: 'app',
      kind: 'warn',
      actor: 'user',
      message: `${label}: ${reason}; nothing was written`,
      event: { action: 'bundle.failed', main, profile, error: reason },
    });

  /** The folder profiles ask for a parent folder and make `<name>-bundle` in it. */
  async function exportBundleAs(profile: BundleProfile) {
    const src = deps.pdf;
    const label = 'paper bundle export';
    if (!src) {
      failed('', profile, label, 'no compiled pdf to export: compile first');
      return;
    }
    const name = stem(src.mainRel);
    const to =
      profile === 'single-file'
        ? await pickFile('Export Paper Bundle as One File', name, 'HTML', 'html')
        : await pickFolder('Export Paper Bundle: choose a parent folder', `${name}-bundle`);
    if (!to) return;
    const write = (overwrite: boolean) =>
      exportBundle(src.rootId, src.mainRel, to.dest, profile, overwrite);
    const o = await runJob(`${profile} bundle`, () => writeTo(to, write));
    if (!o) return;
    if (o.status === 'cancelled') {
      cancelled(src.mainRel, profile, label, o.message);
      return;
    }
    const r = o.exported;
    if (!r) {
      failed(src.mainRel, profile, label, o.message);
      return;
    }
    const notes = r.warnings.map((w) => w.message).join('; ');
    if (r.warnings.length > 0) setBundleReport(makeReport(profile, r));
    emit({
      scope: 'app',
      kind: r.warnings.length > 0 ? 'warn' : 'success',
      actor: 'user',
      message:
        `exported a ${profile} bundle to ${r.path} (${r.bytes} bytes)` +
        (notes ? `: ${notes}` : '').slice(0, 400),
      event: {
        action: 'bundle.exported',
        main: src.mainRel,
        profile,
        path: r.path,
        bytes: r.bytes,
        widgets: r.widgets,
        warnings: r.warnings.length,
      },
    });
  }

  /** One command: export the single-file bundle to a scratch folder and open it. */
  async function previewBundle() {
    const src = deps.pdf;
    const profile: BundleProfile = 'single-file';
    if (!src) {
      failed('', profile, 'preview', 'no compiled pdf to preview: compile first');
      return;
    }
    const o = await runJob('browser preview', () => exportPreview(src.rootId, src.mainRel));
    if (!o) return;
    if (o.status === 'cancelled') {
      cancelled(src.mainRel, profile, 'preview', o.message);
      return;
    }
    const r = o.exported;
    if (!r) {
      failed(src.mainRel, profile, 'preview', o.message);
      return;
    }
    if (r.warnings.length > 0) setBundleReport(makeReport(profile, r));
    emit({
      scope: 'app',
      kind: r.warnings.length > 0 ? 'warn' : 'success',
      actor: 'user',
      message: `opened a preview of ${src.mainRel} in the browser (${r.path})`.slice(0, 400),
      event: {
        action: 'bundle.exported',
        main: src.mainRel,
        profile,
        path: r.path,
        bytes: r.bytes,
        widgets: r.widgets,
        warnings: r.warnings.length,
      },
    });
  }

  return {
    exportPdfAs,
    exportZipAs,
    exportBundleAs,
    previewBundle,
    bundleReport,
    run,
    cancelExport,
    closeBundleReport: () => setBundleReport(null),
  };
}
