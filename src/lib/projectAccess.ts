import { bindProjectRoot } from './fs-provider';
import { request } from './core-request.tauri';

/**
 * Open a project.
 *
 * Asks the backend to validate `root` (absolute, resolvable, a directory)
 * and register it as a session root, then binds it for the desktop file
 * seam so project paths resolve to the core file service. No Tauri fs-scope
 * grant is minted: core owns every project path, including the watcher.
 *
 * Failure contract: `{ok:false}` with a message, never a throw.
 */
export type OpenResult = {
  ok: boolean;
  path: string | null;
  rootId: string | null;
  error: string | null;
};

export async function openProjectRoot(root: string): Promise<OpenResult> {
  try {
    const p = await request('projectOpen', { path: root });
    bindProjectRoot(p.rootId, p.path);
    return { ok: true, path: p.path, rootId: p.rootId, error: null };
  } catch (e) {
    return { ok: false, path: null, rootId: null, error: String(e) };
  }
}
