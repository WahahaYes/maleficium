// session.ts — what this window has heard of the session's projects, folded
// from its events by a pure reducer. The store over it is `useSession`.

import type { JobInfo, MainResolution, SessionEvent } from './generated/api';

export interface SessionProject {
  /** The main file; null before an event told of one. */
  main: MainResolution | null;
  /** The pdf of each main file, as its last compile or clean left it; null without one. */
  outputs: ReadonlyMap<string, string | null>;
  /** Files changed on disk that the window has not looked at. */
  changed: ReadonlySet<string>;
  /** Changes were missed: any file may have changed since the window last looked. */
  missed: boolean;
  /** The compiles asked for in it that run or wait, in the order they were asked for. */
  compiles: readonly JobInfo[];
}

/** The session's projects by root id. */
export type SessionState = ReadonlyMap<string, SessionProject>;

/** The window looked at a project's changed files. */
type OwnEvent = { event: 'changesSeen'; rootId: string };

const HEARD_NOTHING: SessionProject = {
  main: null,
  outputs: new Map(),
  changed: new Set(),
  missed: false,
  compiles: [],
};

/** `s` after `e`. */
export function reduceSession(s: SessionState, e: SessionEvent | OwnEvent): SessionState {
  if (e.event === 'log') return s;
  const project = s.get(e.rootId) ?? HEARD_NOTHING;
  const becomes = (now: Partial<SessionProject>) =>
    new Map(s).set(e.rootId, { ...project, ...now });
  switch (e.event) {
    case 'mainChanged':
      return becomes({ main: e.main });
    case 'outputChanged':
      return becomes({ outputs: new Map(project.outputs).set(e.main, e.pdfPath) });
    case 'filesChanged': {
      const changed = new Set(project.changed);
      for (const c of e.changes) changed.add(c.rel);
      return becomes({ changed, missed: project.missed || e.changes.length === 0 });
    }
    case 'job': {
      if (e.job.kind !== 'compile') return s;
      const others = project.compiles.filter((c) => c.id !== e.job.id);
      if (e.job.state.type === 'ended') return becomes({ compiles: others });
      const isKnown = others.length < project.compiles.length;
      return becomes({
        compiles: isKnown
          ? project.compiles.map((c) => (c.id === e.job.id ? e.job : c))
          : [...others, e.job],
      });
    }
    case 'changesSeen':
      return becomes({ changed: HEARD_NOTHING.changed, missed: false });
  }
}
