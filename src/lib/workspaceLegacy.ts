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

export const setLog = (line: string): void => workspace.setStatus(line);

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
