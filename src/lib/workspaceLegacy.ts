// workspaceLegacy.ts — setter and ref shims over the workspace store, for the
// hooks that still take React setters and mirror refs as parameters. Only
// App.tsx imports this file (ESLint enforces it). A hook that reads the store
// itself stops taking its shims, and a shim nothing takes is deleted.

import type { Dispatch, MutableRefObject, SetStateAction } from 'react';
import type { BufferState } from './buffers';
import { workspace } from './workspace';

type Buffers = Map<string, BufferState>;

export const setBuffers: Dispatch<SetStateAction<Buffers>> = (next) =>
  workspace.mapBuffers(typeof next === 'function' ? next : () => next);

/** The editor's text derives from the active buffer, so there is nothing to set. */
export const setTex = (): void => {};

/** Show `path`, keeping the kind of view. */
export const setFileName = (path: string): void =>
  workspace.activate(path, workspace.get().active.kind);

/** Show `path` as a preview; null returns a preview to a text view. */
export const setPreviewFile = (path: string | null): void => {
  const { active } = workspace.get();
  if (path !== null) workspace.activate(path, 'preview');
  else if (active.kind === 'preview') workspace.activate(active.path, 'text');
};

/** Show `path` as a large-file placeholder; null returns one to a text view. */
export const setLargeFile = (path: string | null): void => {
  const { active } = workspace.get();
  if (path !== null) workspace.activate(path, 'large');
  else if (active.kind === 'large') workspace.activate(active.path, 'text');
};

export const setLog = (line: string): void => workspace.setStatus(line);

// The project arrives as two calls, root then id; it is set once the id is known.
let pendingRoot: string | null = null;
let pendingRootId: string | null = null;
const setProject = () =>
  workspace.setProject(
    pendingRoot !== null && pendingRootId !== null
      ? { root: pendingRoot, rootId: pendingRootId }
      : null,
  );
export const setRoot = (root: string | null): void => {
  pendingRoot = root;
  pendingRootId = null;
  setProject();
};
export const setProjectId = (rootId: string | null): void => {
  pendingRootId = rootId;
  setProject();
};

/** A ref whose `current` reads the store. */
function liveRef<T>(read: () => T): MutableRefObject<T> {
  return {
    get current() {
      return read();
    },
    set current(_value: T) {},
  };
}

export const fileNameRef = liveRef(() => workspace.get().active.path);
export const buffersRef = liveRef(() => workspace.get().buffers);
export const rootRef = liveRef(() => workspace.get().project?.root ?? null);
