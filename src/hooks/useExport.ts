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
import { emit, errorText } from '../lib/events';
import type { BundleProfile, ExportKind } from '../lib/generated/events';
import type { ExportOutcome, JobStarted } from '../lib/generated/api';
import type { PreviewSource, SessionRoot } from '../lib/preview-bus';
import { makeReport, type BundleReport } from '../lib/bundleReport';
import { baseName, joinPath } from '../lib/paths';
import { cancelRun, canCancel, startRun, type ExportRun } from '../lib/exportProgress';

/** The last path segment without a `.tex` suffix, for default file names. */
function stem(path: string): string {
  const base = baseName(path);
  return base.endsWith('.tex') ? base.slice(0, -4) : base;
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

  /** Run one export job under the progress bar: how it ended. */
  async function runJob(label: string, start: () => Promise<JobStarted>): Promise<ExportOutcome> {
    try {
      return await exportJob(start, {
        started: ({ job }) => setRun(startRun(label, job)),
        line: () => {},
        // Cancel shows only once the job has started.
        cancelAsked: () => false,
      });
    } catch (err) {
      return { status: 'failed', message: errorText(err, 300), exported: null };
    } finally {
      setRun(null);
    }
  }
  const report = (kind: ExportKind, r: Promise<{ path: string; bytes: number }>) =>
    r.then(
      (e) =>
        emit({
          scope: 'app',
          kind: 'success',
          actor: 'user',
          message: `exported ${kind} to ${e.path} (${e.bytes} bytes)`,
          event: { action: 'export.done', kind, path: e.path, bytes: e.bytes },
        }),
      (err: unknown) =>
        emit({
          scope: 'app',
          kind: 'error',
          actor: 'user',
          message: `export ${kind} failed: ` + errorText(err),
          event: { action: 'export.failed', kind, error: errorText(err) },
        }),
    );

  async function exportPdfAs() {
    const src = deps.pdf;
    if (!src) {
      await report('pdf', Promise.reject(new Error('no compiled pdf to export: compile first')));
      return;
    }
    const dest = await dialog().saveFile({
      title: 'Export PDF',
      defaultPath: stem(src.mainRel) + '.pdf',
      filters: [{ name: 'PDF', extensions: ['pdf'] }],
    });
    if (dest) await report('pdf', exportPdf(src.rootId, src.mainRel, dest));
  }

  async function exportZipAs() {
    const p = deps.project;
    if (!p) {
      await report('zip', Promise.reject(new Error('open a project to export it')));
      return;
    }
    const dest = await dialog().saveFile({
      title: 'Export Project as Zip',
      defaultPath: stem(p.path) + '.zip',
      filters: [{ name: 'Zip archive', extensions: ['zip'] }],
    });
    if (dest) await report('zip', exportZip(p.rootId, dest));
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
    const single = profile === 'single-file';
    const picked = single
      ? await dialog().saveFile({
          title: 'Export Paper Bundle as One File',
          defaultPath: stem(src.mainRel) + '.html',
          filters: [{ name: 'HTML', extensions: ['html'] }],
        })
      : await dialog().openDirectory({ title: 'Export Paper Bundle: choose a parent folder' });
    if (!picked) return;
    const dest = single ? picked : joinPath(picked, stem(src.mainRel) + '-bundle');
    // No approval gate: approval decides what runs inside the app, and an
    // export ships every widget live under the reader's sandbox (a revoked
    // or invalid runtime as its poster, with a warning).
    const o = await runJob(`${profile} bundle`, () =>
      exportBundle(src.rootId, src.mainRel, dest, profile),
    );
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
