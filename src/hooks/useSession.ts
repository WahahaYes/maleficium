import { useSyncExternalStore } from 'react';
import { errorText } from '../lib/errorText';
import { subscribe } from '../lib/service.tauri';
import { reduceSession, type SessionState } from '../lib/session';
import { workspace } from '../lib/workspace';

let state: SessionState = new Map();
const readers = new Set<() => void>();
let listening = false;

function take(e: Parameters<typeof reduceSession>[1]) {
  const next = reduceSession(state, e);
  if (next === state) return;
  state = next;
  readers.forEach((changed) => changed());
}

/** The first reader subscribes to the session's events, for every reader. */
function read(changed: () => void) {
  readers.add(changed);
  if (!listening) {
    listening = true;
    subscribe(take).catch((e: unknown) => {
      listening = false;
      workspace.setStatus('no live updates from the session: ' + errorText(e));
    });
  }
  return () => readers.delete(changed);
}

/** A value read from what this window heard of the session. `select` as in `useWorkspace`. */
export function useSession<T>(select: (s: SessionState) => T): T {
  return useSyncExternalStore(read, () => select(state));
}

/** Whether the session's events reach this window. */
export function hearsSession() {
  return listening;
}

/** The changed files of `root` were looked at. */
export function changesSeen(root: string) {
  take({ event: 'changesSeen', root });
}
