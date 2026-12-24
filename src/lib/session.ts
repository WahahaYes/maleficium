// session.ts — what this window has heard of the session's projects, folded
// from its events by a pure reducer. The store over it is `useSession`.

import type { OutputStamp, SessionEvent } from './generated/api';
import type { WatchChange } from './generated/events';

export interface SessionProject {
  /** The main file the user last chose while this window listened (root-relative). */
  main: string | null;
  /** The pdf of each main file, as its last compile or clean left it; null without one. */
  outputs: ReadonlyMap<string, OutputStamp | null>;
  /** Files changed on disk that the window has not looked at, each with its latest change. */
  changed: ReadonlyMap<string, WatchChange>;
  /** Changes were missed: any file may have changed since the window last looked. */
  missed: boolean;
}

/** The session's projects by root id. */
export type SessionState = ReadonlyMap<string, SessionProject>;

/** The window looked at a project's changed files. */
type ChangesSeen = { event: 'changesSeen'; root: string };

const HEARD_NOTHING: SessionProject = {
  main: null,
  outputs: new Map(),
  changed: new Map(),
  missed: false,
};

export function reduceSession(s: SessionState, e: SessionEvent | ChangesSeen): SessionState {
  if (e.event === 'job' || e.event === 'updated') return s;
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
      const changed = new Map(project.changed);
      for (const c of e.changes) changed.set(c.rel, c.change);
      return becomes({ changed, missed: project.missed || e.changes.length === 0 });
    }
    case 'changesSeen':
      return becomes({ changed: HEARD_NOTHING.changed, missed: false });
  }
}
