// compileStatus.ts — what the status bar says: a compile's progress or result,
// or whatever else was said last.

import { compileLogText } from './compile';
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
export function progressLabel(p: Progress): string | null {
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

export interface StatusLine {
  /** A compile that is `installing` gets the TeX files first. */
  phase: 'idle' | 'installing' | 'compiling' | 'success' | 'failure';
  /** When the compile that runs began, in milliseconds since 1970; null while it installs. */
  since: number | null;
  message: string;
  /** The pdf's path, beside the result that left it. */
  title?: string;
}

/**
 * The status line over the compile `job` of the document on view, last heard of
 * at the moment `jobAt`. The newer of the compile and what was `said` has the
 * message. That a compile runs shows beside either, its result beside its own
 * message alone.
 */
export function statusLine({
  starting,
  job,
  jobAt,
  said,
  saidAt,
}: {
  /** A compile was asked for that the session has not told of. */
  starting: boolean;
  job: JobInfo | undefined;
  jobAt: number;
  said: string;
  saidAt: number;
}): StatusLine {
  const state = job?.state;
  if (job && state && state.type !== 'ended') {
    const now =
      state.type === 'waiting'
        ? 'waiting for another compile to end'
        : (progressLabel(job.progress) ?? job.main);
    const installing = job.progress.phase === 'tex-files';
    return {
      phase: installing ? 'installing' : 'compiling',
      since: state.type === 'running' && !installing ? state.sinceMs : null,
      message: jobAt > saidAt ? now : said,
    };
  }
  if (starting) return { phase: 'compiling', since: null, message: said };
  const outcome = state?.type === 'ended' ? state.outcome : null;
  if (!job || jobAt <= saidAt || outcome?.kind !== 'compile')
    return { phase: 'idle', since: null, message: said };
  return {
    phase: outcome.status === 'success' ? 'success' : 'failure',
    since: null,
    message: compileLogText(outcome, job.main),
    title: outcome.pdfPath ?? undefined,
  };
}
