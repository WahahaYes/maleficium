// useExport.ts — export the shown pdf, or the project's sources as a zip, to
// a place the user picks outside the project. The log says how each one ended.

import { useState } from 'react';
import { exportJob } from '../lib/compile';
import { confirm, pickDirectory, pickSaveFile } from '../lib/dialogs.tauri';
import type { ExportAnswer, JobStarted } from '../lib/generated/api';
import { baseName, joinPath, withExtension } from '../lib/paths';
import { mainOf, type ProjectFile } from '../lib/projectFile';
import { request } from '../lib/service.tauri';
import { tell } from '../lib/tell';
import { needsTexFiles } from '../lib/texFiles';
import type { Project } from '../lib/workspace';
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

/**
 * Export to `dest`. What is there is replaced once the user has said so: in
 * the save dialog (`asked`), or here when the service finds it there. Rejects
 * when they do not.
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
    if (!replace) throw new Error('kept');
  }
}

export function useExport(deps: {
  /** The main file whose pdf shows. */
  pdf: ProjectFile | null;
  project: Project | null;
}) {
  const [run, setRun] = useState<ExportRun | null>(null);

  async function cancelExport() {
    if (!canCancel(run)) return;
    setRun(cancelRun);
    try {
      await request('jobCancel', { job: run.job });
    } catch {
      // The job already finished: its own outcome stands.
    }
  }

  /** Run one export job of the paper, with its progress in the status bar. */
  async function runJob(label: string, start: (src: ProjectFile) => Promise<JobStarted>) {
    const src = deps.pdf;
    if (!src) return;
    try {
      const missing = await needsTexFiles();
      if (missing) return tell(missing);
      // Cancel shows only once the job has started.
      await exportJob(
        () => start(src),
        (job) => setRun(startRun(label, job)),
      );
    } catch {
      // Logged, or the user kept what was there.
    } finally {
      setRun(null);
    }
  }

  async function exportPdfAs() {
    const src = deps.pdf;
    const to = src && (await pickFile('Export PDF', stem(src), 'PDF', 'pdf'));
    if (!to) return;
    const { dest } = to;
    await writeTo(to, (overwrite) =>
      request('exportPdf', { ...mainOf(src), dest, overwrite }),
    ).catch(() => {});
  }

  async function exportZipAs() {
    const p = deps.project;
    const to = p && (await pickFile('Export Project as Zip', stem(p.root), 'Zip archive', 'zip'));
    // The zip holds what is on disk.
    if (!to || (await saveAll()).length > 0) return;
    const { dest } = to;
    await writeTo(to, (overwrite) =>
      request('exportZip', { rootId: p.rootId, dest, overwrite }),
    ).catch(() => {});
  }

  /** Ask for a parent folder and make `<name>-bundle` in it. */
  async function exportBundleAs() {
    const src = deps.pdf;
    const title = 'Export Paper Bundle: choose a parent folder';
    const to = src && (await pickFolder(title, `${stem(src)}-bundle`));
    if (!to) return;
    const { dest } = to;
    await runJob('paper bundle', (src) =>
      writeTo(to, (overwrite) => request('exportBundle', { ...mainOf(src), dest, overwrite })),
    );
  }

  /** Open the page of the last compile in the browser. There it follows each later compile. */
  const previewBundle = () =>
    runJob('browser preview', (src) => request('exportPreview', { ...mainOf(src), open: true }));

  return {
    exportPdfAs,
    exportZipAs,
    exportBundleAs,
    previewBundle,
    run,
    cancelExport,
  };
}
