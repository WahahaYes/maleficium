// compileStatus.ts — what the status bar says of a compile that runs.

import type { JobInfo, Progress, TexFiles } from './generated/api';
import { amount } from './texFiles';

/** Where the install of the TeX files is. */
function texFilesText({ step, done, total }: TexFiles): string {
  const soFar = `the TeX files: ${amount(done)} of ${amount(total)}`;
  switch (step) {
    case 'waiting':
      return 'waiting for another install or removal of the TeX files';
    case 'download':
      return `downloading ${soFar}`;
    case 'check':
      return `checking ${soFar}`;
    case 'unpack':
      return `unpacking ${soFar}`;
  }
}

/** One short status-bar line for a running compile, or null before any signal. */
function progressLabel(p: Progress): string | null {
  switch (p.phase) {
    case null:
      return null;
    case 'tex-files':
      return p.texFiles ? texFilesText(p.texFiles) : null;
    case 'format':
      return 'format';
    case 'tex':
      return `TeX pass ${p.pass}` + (p.detail ? ` (${p.detail})` : '');
    case 'bibliography':
      return p.detail ?? 'bibtex';
    case 'xdvipdfmx':
      return 'PDF';
    case 'writing':
      return `writing ${p.detail ?? 'output'}`;
  }
}

/** A compile that runs. One that is `installing` gets the TeX files first. */
export interface Running {
  phase: 'installing' | 'compiling';
  /** When it began, in milliseconds since 1970; null while it installs. */
  since: number | null;
  message: string;
}

/**
 * What the compile `job` of the document on view does now; null when it ended.
 * `starting` says that one was asked for that the session has not told of.
 */
export function runningOf(starting: boolean, job: JobInfo | undefined): Running | null {
  if (!job || job.state.type === 'ended')
    return starting ? { phase: 'compiling', since: null, message: '' } : null;
  const installing = job.progress.phase === 'tex-files';
  return {
    phase: installing ? 'installing' : 'compiling',
    since: job.state.type === 'running' && !installing ? job.state.sinceMs : null,
    message:
      job.state.type === 'waiting'
        ? 'waiting for another compile to end'
        : (progressLabel(job.progress) ?? job.main),
  };
}
