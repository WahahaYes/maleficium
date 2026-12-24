import { bindProjectRoot } from './fs-provider';
import type { Watch } from './generated/api';
import { request } from './service.tauri';

/**
 * Open a project.
 *
 * Asks the backend to validate `root` (absolute, resolvable, a directory)
 * and register it as a session root, then binds it for the desktop file
 * seam so project paths resolve to the service. No Tauri fs-scope
 * grant is minted: the service owns every project path, including the watcher.
 * Every open is matched by one `closeProjectRoot`.
 *
 * Failure contract: `{ok:false}` with a message, never a throw.
 */
export type OpenResult = {
  ok: boolean;
  path: string | null;
  rootId: string | null;
  watch: Watch | null;
  error: string | null;
};

export async function openProjectRoot(root: string): Promise<OpenResult> {
  try {
    const p = await request('projectOpen', { path: root });
    bindProjectRoot(p.rootId, p.path);
    return { ok: true, path: p.path, rootId: p.rootId, watch: p.watch, error: null };
  } catch (e) {
    return { ok: false, path: null, rootId: null, watch: null, error: String(e) };
  }
}

/** Whether the session hears of changes to an open project's files now; null when it cannot say. */
export async function projectWatch(rootId: string): Promise<Watch | null> {
  const info = await request('sessionInfo', {}).catch(() => null);
  return info?.projects.find((p) => p.rootId === rootId)?.watch ?? null;
}

/** Take back one open of a project, and this window's unsaved text in it. */
export async function closeProjectRoot(rootId: string): Promise<void> {
  await request('projectClose', { rootId }).catch(() => {
    /* left open, the project costs its watcher until the app exits */
  });
}
