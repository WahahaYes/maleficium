// session.ts — what this window has heard of the session's projects, folded
// from its events by a pure reducer. The store over it is `useSession`.

import type { JobKind, SessionEvent } from './generated/api';
import type { WatchChange } from './generated/events';

export interface SessionProject {
  /** The main file the user last chose while this window listened (root-relative). */
  main: string | null;
  /** The running job, or the last one to end. */
  job: { id: string; kind: JobKind; main: string; running: boolean } | null;
  /** Files changed on disk that the window has not looked at, each with its latest change. */
  changed: ReadonlyMap<string, WatchChange>;
}

/** The session's projects by root id. */
export type SessionState = ReadonlyMap<string, SessionProject>;

/** The window looked at a project's changed files. */
type ChangesSeen = { event: 'changesSeen'; root: string };

const HEARD_NOTHING: SessionProject = { main: null, job: null, changed: new Map() };

export function reduceSession(s: SessionState, e: SessionEvent | ChangesSeen): SessionState {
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
    case 'job': {
      const { job } = project;
      const running = e.update.type !== 'done';
      if (job?.id === e.job && job.running === running) return s;
      // A queued job can end while another runs.
      if (!running && job?.running && job.id !== e.job) return s;
      return becomes({ job: { id: e.job, kind: e.kind, main: e.main, running } });
    }
    case 'filesChanged': {
      const changed = new Map(project.changed);
      for (const c of e.changes) changed.set(c.rel, c.change);
      return becomes({ changed });
    }
    case 'changesSeen':
      return becomes({ changed: HEARD_NOTHING.changed });
  }
}
