// recentProjects.ts — on-device store of opened projects + recents.
//
// Remembers opened project roots (most-recent-first) so launch restores the
// last project instead of an empty shell. Storage is app-local only: the
// project dir is never touched. Entries are validated on read (absolute,
// trimmed, deduped, capped); stale roots are pruned at restore time.

import { readPref, writePref } from './prefs';
import { isAbsolutePath } from './paths';

/** Cap: recents are a short jump-list, not a log. */
export const MAX_RECENT_PROJECTS = 10;

function clean(list: unknown): string[] {
  if (!Array.isArray(list)) return [];
  const seen = new Set<string>();
  const out: string[] = [];
  for (const item of list) {
    if (typeof item !== 'string') continue;
    const p = item.trim();
    if (!p || !isAbsolutePath(p) || seen.has(p)) continue;
    seen.add(p);
    out.push(p);
  }
  return out.slice(0, MAX_RECENT_PROJECTS);
}

/** Most-recent-first project roots (possibly stale). */
export function getRecentProjects(): string[] {
  try {
    const raw = readPref('recentProjects');
    if (!raw) return [];
    return clean(JSON.parse(raw));
  } catch {
    // Unparseable stored recents: start with none.
    return [];
  }
}

/** Record an open: moves `root` to the front, dedupes, caps. */
export function touchRecentProject(root: string): string[] {
  const p = root.trim();
  const next = clean([p, ...getRecentProjects()]);
  writePref('recentProjects', JSON.stringify(next));
  return next;
}

/** Drop roots that no longer resolve. */
export function pruneRecentProjects(keep: (root: string) => boolean): string[] {
  const next = getRecentProjects().filter(keep);
  writePref('recentProjects', JSON.stringify(next));
  return next;
}

/** What launch opens: the first recent that resolves, else the Welcome project. */
export type LaunchTarget = { open: string } | 'welcome';

/**
 * The launch choice over most-recent-first `recents`. `resolves` grants and
 * checks one root, returning its canonical path or null when it is stale.
 */
export async function launchTarget(
  recents: readonly string[],
  resolves: (root: string) => Promise<string | null>,
): Promise<LaunchTarget> {
  for (const root of recents) {
    const open = await resolves(root);
    if (open) return { open };
  }
  return 'welcome';
}
