import { useSyncExternalStore } from 'react';
import { errorText } from '../lib/errorText';
import type { LogEntry, MainResolution, SessionEvent } from '../lib/generated/api';
import { addEntries, addNotice, isUpdate, LOG_HELD } from '../lib/logView';
import { request, subscribe } from '../lib/service.tauri';
import { reduceSession, type SessionState } from '../lib/session';
import { tell } from '../lib/tell';
import { workspace } from '../lib/workspace';

let state: SessionState = new Map();
let log: readonly LogEntry[] = [];
let notices: readonly LogEntry[] = [];
/** The jobs this window was told of, also those that `state` has let go of. */
const told = new Set<string>();
const readers = new Set<() => void>();
let asked = false;
let listening = true;

/** How long after a subscribe that failed the next one comes. */
const RETRY_MS = 1000;

function take(e: Parameters<typeof reduceSession>[1]) {
  if (e.event === 'job') told.add(e.job.id);
  if (e.event === 'compilesRead') for (const { id } of e.compiles) told.add(id);
  state = reduceSession(state, e);
  readers.forEach((changed) => changed());
}

function takeLog(more: readonly LogEntry[]) {
  log = addEntries(log, more);
  readers.forEach((changed) => changed());
}

/** Close the notice of the entry `seq`. */
export function closeNotice(seq: number) {
  notices = notices.filter((n) => n.seq !== seq);
  readers.forEach((changed) => changed());
}

function hear(e: SessionEvent) {
  if (e.event !== 'log') return take(e);
  notices = addNotice(notices, e);
  takeLog([e]);
}

/** Ask how the open projects are now: what the events do not tell, or told before they were heard. */
export function readSession(): Promise<void> {
  return request('sessionInfo', {}).then(
    ({ projects, rev }) => {
      for (const { rootId, main, compiles } of projects) {
        heardMain(rootId, main);
        take({ event: 'compilesRead', rootId, rev, compiles });
      }
    },
    (e: unknown) => tell(`Could not read the session: ${errorText(e)}`),
  );
}

/** Subscribe to the session's events, again until it works. */
function listen() {
  // What was logged before the events came. Of that, only an update is still a notice.
  const tail = { since: null, rootId: null, max: LOG_HELD };
  subscribe(hear).then(
    () => {
      const rootId = workspace.get().project?.rootId;
      if (!listening && rootId) {
        // Any file of the open project may have changed unheard.
        hear({ event: 'filesChanged', rootId, changes: [] });
      }
      listening = true;
      request('logTail', tail).then(
        (entries) => {
          notices = entries.filter(isUpdate).reduce(addNotice, notices);
          takeLog(entries);
        },
        (e: unknown) => tell(`Could not read the log: ${errorText(e)}`),
      );
      void readSession();
    },
    () => {
      listening = false;
      setTimeout(listen, RETRY_MS);
    },
  );
}

/** The first reader subscribes, for every reader. */
function read(changed: () => void) {
  readers.add(changed);
  if (!asked) {
    asked = true;
    listen();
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

/** The log entries on show as notices, oldest first. */
export function useNotices(): readonly LogEntry[] {
  return useSyncExternalStore(read, () => notices);
}

/** Whether the session's events reach this window, as far as it knows. */
export function hearsSession() {
  return listening;
}

/** An answer of the session said which main file `rootId` has. */
export function heardMain(rootId: string, main: MainResolution) {
  take({ event: 'mainChanged', rootId, main });
}

/** What this window has heard of the project `rootId`. */
export const heardOf = (rootId: string) => state.get(rootId);

/** Resolves once this window was told of `job`. */
export function jobTold(job: string): Promise<void> {
  return new Promise((resolve) => {
    const look = () => {
      if (!told.has(job)) return;
      readers.delete(look);
      resolve();
    };
    readers.add(look);
    look();
  });
}

/** This window compiled `file` of `rootId` by hand, or with null its main file. */
export function compiledByHand(rootId: string, file: string | null) {
  take({ event: 'compiledByHand', rootId, file });
}

/** The changed files of `rootId` were looked at. */
export function changesSeen(rootId: string) {
  take({ event: 'changesSeen', rootId });
}
