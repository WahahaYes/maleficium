import { useSyncExternalStore } from 'react';
import { workspace, type WorkspaceState } from '../lib/workspace';

/**
 * A value read from the app's workspace, re-rendering when it changes.
 * `select` returns the state, one of its fields, or a primitive derived from
 * it: a new object on every call would never settle.
 */
export function useWorkspace<T>(select: (s: WorkspaceState) => T): T {
  return useSyncExternalStore(workspace.subscribe, () => select(workspace.get()));
}
