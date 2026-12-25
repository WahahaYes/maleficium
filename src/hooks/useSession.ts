import { useSyncExternalStore } from 'react';
import { errorText } from '../lib/errorText';
import type { LogEntry, SessionEvent } from '../lib/generated/api';
import { addEntries, LOG_HELD } from '../lib/logView';
import { request, subscribe } from '../lib/service.tauri';
import { reduceSession, type SessionState } from '../lib/session';
import { workspace } from '../lib/workspace';

let state: SessionState = new Map();
let log: readonly LogEntry[] = [];
let updated = false;
const readers = new Set<() => void>();
let listening = false;

function take(e: Parameters<typeof reduceSession>[1]) {
  const next = reduceSession(state, e);
  if (next === state) return;
  state = next;
  readers.forEach((changed) => changed());
}

function takeLog(more: readonly LogEntry[]) {
  log = addEntries(log, more);
  readers.forEach((changed) => changed());
}

function takeUpdated() {
  updated = true;
  readers.forEach((changed) => changed());
}

function hear(e: SessionEvent) {
  if (e.event === 'log') takeLog([e]);
  else if (e.event === 'updated') takeUpdated();
  else take(e);
}

/** The first reader subscribes to the session's events, for every reader. */
function read(changed: () => void) {
  readers.add(changed);
  if (!listening) {
    listening = true;
    // What was logged, and whether the app was updated, before the events came.
    const tail = { since: null, kinds: null, minLevel: null, rootId: null, max: LOG_HELD };
    subscribe(hear).then(
      () => {
        request('logTail', tail).then(takeLog, (e: unknown) =>
          workspace.setStatus('could not read the log: ' + errorText(e)),
        );
        request('sessionInfo', {}).then(
          (info) => info.updated && takeUpdated(),
          (e: unknown) => workspace.setStatus('could not look for an update: ' + errorText(e)),
        );
      },
      (e: unknown) => {
        listening = false;
        workspace.setStatus('no live updates from the session: ' + errorText(e));
      },
    );
  }
  return () => readers.delete(changed);
}

/** A value read from what this window heard of the session. `select` as in `useWorkspace`. */
export function useSession<T>(select: (s: SessionState) => T): T {
  return useSyncExternalStore(read, () => select(state));
}

/** The session's newest log entries, in order. */
export function useSessionLog(): readonly LogEntry[] {
  return useSyncExternalStore(read, () => log);
}

/** Whether Maleficium or its engine was replaced since the app started. */
export function useUpdated(): boolean {
  return useSyncExternalStore(read, () => updated);
}

/** Whether the session's events reach this window. */
export function hearsSession() {
  return listening;
}

/** The changed files of `root` were looked at. */
export function changesSeen(root: string) {
  take({ event: 'changesSeen', root });
}
