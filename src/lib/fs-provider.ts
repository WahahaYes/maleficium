// fs-provider.ts — the filesystem seam.
//
// Primitives only: higher-level helpers (tree walks, mime sniffing, trash
// naming) build on these in their own modules. Absolute path strings are the
// interface currency. No `watch` member: changes on disk come as session
// events (`useSession`).

import { isWindowsPath, relUnder } from './paths';

function pathsEqual(a: string, b: string): boolean {
  const norm = (p: string): string => p.replace(/\\/g, '/').replace(/\/+$/, '');
  const [na, nb] = [norm(a), norm(b)];
  if (isWindowsPath(a) || isWindowsPath(b)) return na.toLowerCase() === nb.toLowerCase();
  return na === nb;
}

export interface FileStat {
  size: number;
  isDirectory: boolean;
}

export interface DirEntry {
  name: string;
  isDirectory: boolean;
}

/** Files of the open projects, by absolute path. A path outside every one throws. */
export interface FsProvider {
  readText(path: string): Promise<string>;
  readBytes(path: string): Promise<Uint8Array>;
  writeBytes(path: string, contents: Uint8Array): Promise<void>;
  listDir(path: string): Promise<DirEntry[]>;
  rename(from: string, to: string): Promise<void>;
  /** Null when the path does not exist. */
  stat(path: string): Promise<FileStat | null>;
}

export interface DialogFilter {
  name: string;
  extensions: string[];
}

export interface DialogProvider {
  openDirectory(opts?: { title?: string; defaultPath?: string }): Promise<string | null>;
  saveFile(opts?: {
    title?: string;
    defaultPath?: string;
    filters?: DialogFilter[];
  }): Promise<string | null>;
  /** Ask with a button named `okLabel` and Cancel: whether the user chose the first. */
  confirm(opts: { title: string; message: string; okLabel: string }): Promise<boolean>;
  /** Say why something the user asked for was not done. */
  refuse(opts: { title: string; message: string }): Promise<void>;
}

let fsImpl: FsProvider | null = null;
let dialogImpl: DialogProvider | null = null;

/** Register the platform implementations. Called once at boot. */
export function setProviders(next: { fs: FsProvider; dialog: DialogProvider }) {
  fsImpl = next.fs;
  dialogImpl = next.dialog;
}

export function fs(): FsProvider {
  if (!fsImpl) throw new Error('fs provider not configured');
  return fsImpl;
}

export function dialog(): DialogProvider {
  if (!dialogImpl) throw new Error('dialog provider not configured');
  return dialogImpl;
}

// Bound project roots: canonical root path → grant root id. Bound at grant
// time (`projectAccess`); grants live for the session, so roots are never
// unbound.
const projectRoots = new Map<string, string>();

/** Register a granted root after `openProjectRoot`. */
export function bindProjectRoot(rootId: string, root: string): void {
  projectRoots.set(root, rootId);
}

/** Forget bound roots (tests only). */
export function clearProjectRoots(): void {
  projectRoots.clear();
}

export interface ProjectPath {
  rootId: string;
  /** `/`-rel under the root; `''` for the root itself. */
  rel: string;
}

/**
 * The bound project holding `abs`, or null. Equality is separator- and
 * (Windows) case-insensitive; a root never claims its siblings (`/p` never
 * matches `/px/a`).
 */
export function lookupProjectRoot(abs: string): ProjectPath | null {
  for (const [root, rootId] of projectRoots) {
    if (pathsEqual(root, abs)) return { rootId, rel: '' };
    const rel = relUnder(root, abs);
    if (rel !== null) return { rootId, rel };
  }
  return null;
}

/** The bound project holding `abs`; throws when there is none. */
export function projectPath(abs: string): ProjectPath {
  const at = lookupProjectRoot(abs);
  if (!at) throw new Error('outside any open project: ' + abs);
  return at;
}
