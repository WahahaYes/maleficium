// session.ts — what this window has heard of the session's projects, folded
// from its events by a pure reducer. The store over it is `useSession`.

import type { JobInfo, MainResolution, OutputStamp, SessionEvent } from './generated/api';

export interface SessionProject {
  /** The main file, the newest that an event or an answer told; null before one. */
  main: MainResolution | null;
  /** The pdf of each main file, as its last compile or clean left it; null without one. */
  outputs: ReadonlyMap<string, OutputStamp | null>;
  /** Files changed on disk that the window has not looked at. */
  changed: ReadonlySet<string>;
  /** Changes were missed: any file may have changed since the window last looked. */
  missed: boolean;
  /**
   * The compiles asked for in it that run or wait, and the last that ended of
   * each main file.
   */
  compiles: readonly Compile[];
  /** Where the compiles were when `sessionInfo` last listed them: older events are in it. */
  rev: number;
  /** The file of Compile This File, shown in place of the main file until that changes. */
  byHand: string | null;
}

/** A compile as the window last heard of it. */
export interface Compile {
  job: JobInfo;
  rev: number;
  /** The `moment` an event told of it; 0 when none did. */
  at: number;
  /** The last lines that the engine printed. */
  lines: readonly string[];
}

/** How many lines of a compile are kept. */
export const LINES_KEPT = 500;

/** The session's projects by root id. */
export type SessionState = ReadonlyMap<string, SessionProject>;

/** What the window itself adds to the session's events. */
type OwnEvent =
  /** It looked at a project's changed files. */
  | { event: 'changesSeen'; rootId: string }
  /** `sessionInfo` listed a project's compiles as they were at `rev`. */
  | { event: 'compilesRead'; rootId: string; rev: number; compiles: readonly JobInfo[] }
  /** It compiled `file` by hand, or with null the main file. */
  | { event: 'compiledByHand'; rootId: string; file: string | null };

const HEARD_NOTHING: SessionProject = {
  main: null,
  outputs: new Map(),
  changed: new Set(),
  missed: false,
  compiles: [],
  rev: 0,
  byHand: null,
};

/** Whether a job runs or waits to. */
export const isOpen = (job: JobInfo) => job.state.type !== 'ended';

/** `all` with `c` in its place, and in that of the one of its main file that ended before it. */
function withCompile(all: readonly Compile[], c: Compile): Compile[] {
  const replaced = ({ job }: Compile) =>
    job.id === c.job.id || (job.main === c.job.main && !isOpen(job) && !isOpen(c.job));
  return [...all.filter((other) => !replaced(other)), c];
}

/** The compile of `main` to show: the one that runs, else that waits, else the last that ended. */
export function compileOf(
  project: Pick<SessionProject, 'compiles'> | undefined,
  main: string | undefined,
): Compile | undefined {
  const own = (project?.compiles ?? []).filter((c) => c.job.main === main);
  const which = (state: JobInfo['state']['type']) => own.find((c) => c.job.state.type === state);
  return which('running') ?? which('waiting') ?? which('ended');
}

/** `s` after `e`, heard at the moment `at`. */
export function reduceSession(
  s: SessionState,
  e: SessionEvent | OwnEvent,
  at: number,
): SessionState {
  if (e.event === 'updated' || e.event === 'log') return s;
  const project = s.get(e.rootId) ?? HEARD_NOTHING;
  const becomes = (now: Partial<SessionProject>) =>
    new Map(s).set(e.rootId, { ...project, ...now });
  switch (e.event) {
    case 'projectClosed': {
      const rest = new Map(s);
      rest.delete(e.rootId);
      return rest;
    }
    case 'mainChanged':
      if (project.main && e.main.rev <= project.main.rev) return s;
      return becomes({
        main: e.main,
        byHand: e.main.rel === project.main?.rel ? project.byHand : null,
      });
    case 'compiledByHand':
      return becomes({ byHand: e.file === project.main?.rel ? null : e.file });
    case 'outputChanged':
      return becomes({ outputs: new Map(project.outputs).set(e.main, e.stamp) });
    case 'filesChanged': {
      const changed = new Set(project.changed);
      for (const c of e.changes) changed.add(c.rel);
      return becomes({ changed, missed: project.missed || e.changes.length === 0 });
    }
    case 'job': {
      if (e.job.kind !== 'compile' || e.rev <= project.rev) return s;
      const lines = project.compiles.find((c) => c.job.id === e.job.id)?.lines ?? [];
      const compile = { job: e.job, rev: e.rev, at, lines };
      return becomes({ compiles: withCompile(project.compiles, compile) });
    }
    case 'jobLine':
      return becomes({
        compiles: project.compiles.map((c) =>
          c.job.id === e.job ? { ...c, lines: [...c.lines, e.text].slice(-LINES_KEPT) } : c,
        ),
      });
    case 'compilesRead': {
      if (e.rev < project.rev) return s;
      const read = e.compiles.map((job) => {
        const known = project.compiles.find((c) => c.job.id === job.id);
        return { job, rev: e.rev, at: known?.at ?? 0, lines: known?.lines ?? [] };
      });
      const since = project.compiles.filter((c) => c.rev > e.rev);
      return becomes({ compiles: since.reduce(withCompile, read), rev: e.rev });
    }
    case 'changesSeen':
      return becomes({ changed: HEARD_NOTHING.changed, missed: false });
  }
}
