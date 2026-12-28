// texFiles.ts — the TeX files every compile reads, which one download puts on
// the computer.

import type { TexInstall } from './generated/api';
import { request } from './service.tauri';

/** A size in words, as `412 MB` or `1.5 GB`. */
export function amount(bytes: number): string {
  return bytes < 1e9 ? `${Math.round(bytes / 1e6)} MB` : `${(bytes / 1e9).toFixed(1)} GB`;
}

/** The install the next compile does first; null once the TeX files are there. */
export async function texInstall(): Promise<TexInstall | null> {
  return (await request('sessionInfo', {})).texInstall ?? null;
}

/**
 * Why the window does not do now what reads the TeX files; null once they are
 * there. Only a compile the user asks for downloads them: anything else the
 * window starts asks this first.
 */
export async function needsTexFiles(): Promise<string | null> {
  if (!(await texInstall())) return null;
  return 'The TeX files are not on this computer. Compile downloads them.';
}
