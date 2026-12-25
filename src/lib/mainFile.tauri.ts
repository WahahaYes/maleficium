// mainFile.tauri.ts — desktop main-file resolution over the operation
// contract. Resolution order, the association store, and `..`
// canonicalization live in the service; this layer only shapes paths.

import { errorText } from './errorText';
import { request } from './service.tauri';
import type { MainResolution } from './generated/api';
import { relUnder } from './paths';

/**
 * Resolve the main file for `root`. `rootId` is the project's grant id
 * (`ProjectInfo.rootId`), the key the explicit association is stored under.
 */
export async function resolveMainFileTauri(
  rootId: string,
  openedFile: string | null,
): Promise<MainResolution> {
  return await request('mainResolve', { rootId, openedAbs: openedFile });
}

/**
 * Persist explicit user association to the service's store, keyed by the grant's
 * `rootId`. Takes the project root + the file's path (absolute or rel);
 * stores rel. Returns why it could not be recorded, or null.
 */
export async function setMainFile(
  rootId: string,
  root: string,
  absOrRelPath: string,
): Promise<string | null> {
  const rel = relUnder(root, absOrRelPath) ?? absOrRelPath;
  return await request('mainSet', { rootId, rel }).then(
    () => null,
    (e: unknown) => `main file not recorded: ${absOrRelPath} (${errorText(e, 120)})`,
  );
}
