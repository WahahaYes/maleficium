// useExport.ts — export the shown pdf, or the project's sources as a zip, to
// a place the user picks outside the project.

import { useState } from 'react';
import {
  cancelJob,
  exportBundle,
  exportJob,
  exportPdf,
  exportPreview,
  exportZip,
} from '../lib/compile';
import { confirm, pickDirectory, pickSaveFile } from '../lib/dialogs.tauri';
import { errorText } from '../lib/errorText';
import type {
  BundleProfile,
  ExportAnswer,
  Exported,
  ExportOutcome,
  JobStarted,
} from '../lib/generated/api';
import type { PreviewSource } from '../lib/preview-bus';
import { makeReport, type BundleReport } from '../lib/bundleReport';
import { baseName, joinPath, withExtension } from '../lib/paths';
import { needsTexFiles } from '../lib/texFiles';
import { workspace } from '../lib/workspace';
import { saveAll } from './useBufferManager';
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
  const picked = await pickSaveFile({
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
  const parent = await pickDirectory({ title });
  return parent ? { dest: joinPath(parent, name), asked: false } : null;
}

/** The user chose to keep what is at the destination. */
class Kept extends Error {}

/**
 * Export to `dest`. What is there is replaced once the user has said so: in
 * the save dialog (`asked`), or here when the service finds it there. Rejects
 * with `Kept` when they do not.
 */
async function writeTo<T extends object>(
  { asked }: Dest,
  write: (overwrite: boolean) => Promise<ExportAnswer<T>>,
): Promise<T> {
  for (let overwrite = asked; ; overwrite = true) {
    const answer = await write(overwrite);
    if (!('taken' in answer)) return answer;
    const replace = await confirm({
      title: 'Replace Export',
      message: `${answer.taken} already exists. Replacing it deletes what it holds now.`,
      okLabel: 'Replace',
    });
    if (!replace) throw new Kept();
  }
}

export function useExport(deps: {
  pdf: PreviewSource | null;
  project: { rootId: string; path: string } | null;
}) {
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
      const missing = await needsTexFiles();
      if (missing) return { status: 'failed', message: missing, exported: null };
      // Cancel shows only once the job has started.
      return await exportJob(start, (job) => setRun(startRun(label, job)));
    } catch (err) {
      if (err instanceof Kept) return null;
      return { status: 'failed', message: errorText(err, 300), exported: null };
    } finally {
      setRun(null);
    }
  }

  /** Say how an export the service answers at once ended. */
  const report = (kind: 'pdf' | 'zip', r: Promise<Exported>) =>
    r.then(
      (e) =>
        workspace.setStatus(
          `exported ${kind} to ${e.path} (${e.bytes} bytes)` + (e.warning ? `: ${e.warning}` : ''),
        ),
      (err: unknown) => {
        if (err instanceof Kept) return;
        workspace.setStatus(`export ${kind} failed: ` + errorText(err));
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
    // The zip holds what is on disk.
    const [unsaved] = await saveAll();
    if (unsaved) {
      workspace.setStatus('export zip failed: ' + unsaved);
      return;
    }
    await report(
      'zip',
      writeTo(to, (overwrite) => exportZip(p.rootId, to.dest, overwrite)),
    );
  }

  /** Say that a bundle or preview, named by `label`, wrote nothing. */
  const failed = (label: string, error: string) =>
    workspace.setStatus(`${label} failed: ${error}`.slice(0, 240));

  /** What a finished run wrote, or null once its end has been said. */
  const written = (label: string, o: ExportOutcome) => {
    if (o.status === 'cancelled') {
      workspace.setStatus(`${label}: ${o.message}; nothing was written`);
      return null;
    }
    if (!o.exported) failed(label, o.message);
    return o.exported;
  };

  /** The folder profiles ask for a parent folder and make `<name>-bundle` in it. */
  async function exportBundleAs(profile: BundleProfile) {
    const src = deps.pdf;
    const label = 'paper bundle export';
    if (!src) {
      failed(label, 'no compiled pdf to export: compile first');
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
    const r = written(label, o);
    if (!r) return;
    const notes = r.warnings.map((w) => w.message).join('; ');
    if (r.warnings.length > 0) setBundleReport(makeReport(profile, r));
    workspace.setStatus(
      `exported a ${profile} bundle to ${r.path} (${r.bytes} bytes)` +
        (notes ? `: ${notes}` : '').slice(0, 400),
    );
  }

  /** One command: export the single-file bundle to a scratch folder and open it. */
  async function previewBundle() {
    const src = deps.pdf;
    const profile: BundleProfile = 'single-file';
    if (!src) {
      failed('preview', 'no compiled pdf to preview: compile first');
      return;
    }
    const o = await runJob('browser preview', () => exportPreview(src.rootId, src.mainRel));
    if (!o) return;
    const r = written('preview', o);
    if (!r) return;
    if (r.warnings.length > 0) setBundleReport(makeReport(profile, r));
    workspace.setStatus(`opened a preview of ${src.mainRel} in the browser (${r.path})`);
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
