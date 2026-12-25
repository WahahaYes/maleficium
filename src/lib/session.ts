// session.ts — what this window has heard of the session's projects, folded
// from its events by a pure reducer. The store over it is `useSession`.

import type { OutputStamp, SessionEvent } from './generated/api';

export interface SessionProject {
  /** The main file last chosen, or renamed, while this window listened (root-relative). */
  main: string | null;
  /** The pdf of each main file, as its last compile or clean left it; null without one. */
  outputs: ReadonlyMap<string, OutputStamp | null>;
  /** Files changed on disk that the window has not looked at. */
  changed: ReadonlySet<string>;
  /** Changes were missed: any file may have changed since the window last looked. */
  missed: boolean;
  /** What the engine printed for the newest compile; null before one. */
  transcript: Transcript | null;
}

export interface Transcript {
  job: string;
  /** The last ones. */
  lines: readonly string[];
  /** The compiles before it: one may run on beside it. */
  older: ReadonlySet<string>;
}

/** How many lines of a compile are kept. */
export const LINES_KEPT = 500;

/** The session's projects by root id. */
export type SessionState = ReadonlyMap<string, SessionProject>;

/** The window looked at a project's changed files. */
type ChangesSeen = { event: 'changesSeen'; root: string };

const HEARD_NOTHING: SessionProject = {
  main: null,
  outputs: new Map(),
  changed: new Set(),
  missed: false,
  transcript: null,
};

export function reduceSession(s: SessionState, e: SessionEvent | ChangesSeen): SessionState {
  if (e.event === 'updated' || e.event === 'log') return s;
  const project = s.get(e.root) ?? HEARD_NOTHING;
  const becomes = (now: Partial<SessionProject>) => new Map(s).set(e.root, { ...project, ...now });
  switch (e.event) {
    case 'projectOpened':
      return becomes({});
    case 'projectClosed': {
      const rest = new Map(s);
      rest.delete(e.root);
      return rest;
    }
    case 'mainChanged':
      return becomes({ main: e.main });
    case 'outputChanged':
      return becomes({ outputs: new Map(project.outputs).set(e.main, e.stamp) });
    case 'filesChanged': {
      const changed = new Set(project.changed);
      for (const c of e.changes) changed.add(c.rel);
      return becomes({ changed, missed: project.missed || e.changes.length === 0 });
    }
    case 'job': {
      if (e.kind !== 'compile' || e.update.type !== 'line') return s;
      let was = project.transcript;
      if (was?.older.has(e.job)) return s;
      if (was?.job !== e.job) {
        const older = was ? new Set(was.older).add(was.job) : new Set<string>();
        was = { job: e.job, lines: [], older };
      }
      const lines = [...was.lines, e.update.text].slice(-LINES_KEPT);
      return becomes({ transcript: { ...was, lines } });
    }
    case 'changesSeen':
      return becomes({ changed: HEARD_NOTHING.changed, missed: false });
  }
}
