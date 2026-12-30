import { request } from './service.tauri';
import type { JobStarted } from './generated/api';

/** How long one poll of an export waits for its end. */
const POLL_MS = 10_000;

/** Start an export job with `start`, tell its id, and wait for its end. */
export async function exportJob(
  start: () => Promise<JobStarted>,
  started: (job: string) => void,
): Promise<void> {
  const { job } = await start();
  started(job);
  const poll = { job, waitMs: POLL_MS, tail: 0 };
  while ((await request('jobPoll', poll)).state.type !== 'ended');
}

/** Whether a missing file is the package the app can add from its own copy. */
export function canAddPackage(reason: string, file: string): boolean {
  return reason === 'not-in-bundle' && file === 'maleficium-interactive.sty';
}
