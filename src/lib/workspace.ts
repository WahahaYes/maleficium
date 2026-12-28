// workspace.ts — what is open: the project, the documents, the one showing,
// and the status line. A plain store outside React; components read it
// through `useWorkspace` and async code reads `workspace.get()`.
//
// State is immutable: an action replaces the fields it changes. Each action is
// a whole user-level change, exported as a pure transition for tests.

import {
  acknowledgeDisk as acknowledgeBuffer,
  dropBuffer,
  enforceBufferCap,
  markSaved as markBufferSaved,
  reloadBuffer,
  renameBuffer,
  updateBuffer,
  type BufferState,
} from './buffers';
import { moment } from './moment';
import { partsOf, type ProjectFile } from './projectFile';

export interface Project {
  /** Its folder on disk. */
  root: string;
  rootId: string;
  /** Whether the session says when its files change on disk. */
  watched: boolean;
}

/** What the editor column shows for the active path. */
export type ViewKind = 'text' | 'preview' | 'large';

export interface WorkspaceState {
  project: Project | null;
  /** Every open document. */
  buffers: Map<ProjectFile, BufferState>;
  /**
   * The document showing; null when none is open. With `fellBack` it shows
   * because another one closed: the user did not open it.
   */
  active: { path: ProjectFile; kind: ViewKind; fellBack?: true } | null;
  /** What was last said in the status line. */
  status: string;
  /** The `moment` it was said. */
  statusAt: number;
  /** Shown after whatever the status bar says, a compile's result too, until something else is said. */
  remark: string | null;
}

export function initialWorkspace(): WorkspaceState {
  return {
    project: null,
    buffers: new Map(),
    active: null,
    status: 'ready',
    statusAt: 0,
    remark: null,
  };
}

/** The active document's text; empty for a preview, a large-file placeholder or no document. */
export function activeText(s: WorkspaceState): string {
  return activeBuffer(s)?.value ?? '';
}

/** The active document's buffer; none for a preview, a large-file placeholder or no document. */
export function activeBuffer(s: WorkspaceState): BufferState | undefined {
  return s.active?.kind === 'text' ? s.buffers.get(s.active.path) : undefined;
}

/** The paths of the open documents and of whatever else is showing. */
export function openPaths(s: WorkspaceState): ProjectFile[] {
  const paths = new Set(s.buffers.keys());
  if (s.active) paths.add(s.active.path);
  return [...paths];
}

const withBuffers = (s: WorkspaceState, buffers: Map<ProjectFile, BufferState>): WorkspaceState =>
  buffers === s.buffers ? s : { ...s, buffers };

/** The transitions, each `(state, …args) => state`. */
export const transitions = {
  /** Open a project; nothing of another one stays on show. */
  setProject: (s: WorkspaceState, project: Project | null): WorkspaceState => ({
    ...s,
    project,
    active: project?.rootId === s.project?.rootId ? s.active : null,
  }),

  /** Add the buffer if the path has none, apply the buffer cap, and show it. */
  openBuffer: (s: WorkspaceState, path: ProjectFile, content: string): WorkspaceState => {
    const buffers = new Map(s.buffers);
    if (!buffers.has(path))
      buffers.set(path, { value: content, dirty: false, disk: content, version: 0 });
    return { ...s, buffers: enforceBufferCap(buffers, path), active: { path, kind: 'text' } };
  },

  /** Show a kept buffer, a preview, or a large-file placeholder. */
  activate: (s: WorkspaceState, path: ProjectFile, kind: ViewKind = 'text'): WorkspaceState =>
    s.active?.path === path && s.active.kind === kind && !s.active.fellBack
      ? s
      : { ...s, active: { path, kind } },

  /** Edit the active document. */
  edit: (s: WorkspaceState, text: string): WorkspaceState =>
    s.active?.kind === 'text' ? withBuffers(s, updateBuffer(s.buffers, s.active.path, text)) : s,

  /** Replace a document's text as an edit: it becomes unsaved. */
  setText: (s: WorkspaceState, path: ProjectFile, text: string): WorkspaceState =>
    withBuffers(s, updateBuffer(s.buffers, path, text)),

  /** Record a save of `text`: a document edited since then stays unsaved. */
  markSaved: (s: WorkspaceState, path: ProjectFile, text: string): WorkspaceState =>
    withBuffers(s, markBufferSaved(s.buffers, path, text)),

  /** Replace a document with what is on disk: saved. */
  reload: (s: WorkspaceState, path: ProjectFile, content: string): WorkspaceState =>
    withBuffers(s, reloadBuffer(s.buffers, path, content)),

  /** Record what the disk holds, keeping the document's text. */
  acknowledgeDisk: (s: WorkspaceState, path: ProjectFile, content: string): WorkspaceState =>
    withBuffers(s, acknowledgeBuffer(s.buffers, path, content)),

  /** Move a document to a new path, and the view with it when it is showing. */
  rename: (s: WorkspaceState, from: ProjectFile, to: ProjectFile): WorkspaceState => {
    const buffers = renameBuffer(s.buffers, from, to);
    const active = s.active?.path === from ? { ...s.active, path: to } : s.active;
    return buffers === s.buffers && active === s.active ? s : { ...s, buffers, active };
  },

  /**
   * Close a document. When it was showing, the most recently opened of the
   * rest shows instead, or nothing when none is left.
   */
  drop: (s: WorkspaceState, path: ProjectFile): WorkspaceState => {
    const buffers = dropBuffer(s.buffers, path);
    if (s.active?.path !== path) return withBuffers(s, buffers);
    const rest = [...buffers.keys()];
    if (rest.length === 0) return { ...s, buffers, active: null };
    return { ...s, buffers, active: { path: rest[rest.length - 1], kind: 'text', fellBack: true } };
  },

  setStatus: (s: WorkspaceState, status: string): WorkspaceState => ({
    ...s,
    status,
    statusAt: moment(),
    remark: null,
  }),

  setRemark: (s: WorkspaceState, remark: string): WorkspaceState => ({ ...s, remark }),

  /** Take back `status`, unless something else was said since. */
  unsay: (s: WorkspaceState, status: string): WorkspaceState =>
    s.status === status ? { ...s, status: 'ready' } : s,
} satisfies Record<string, (s: WorkspaceState, ...args: never[]) => WorkspaceState>;

type Transitions = typeof transitions;
type Actions = {
  [K in keyof Transitions]: Transitions[K] extends (s: WorkspaceState, ...args: infer A) => unknown
    ? (...args: A) => void
    : never;
};

export type Workspace = Actions & {
  get(): WorkspaceState;
  subscribe(listener: () => void): () => void;
};

/** A workspace of its own: the app has one (`workspace`), each test makes one. */
export function createWorkspace(initial: Partial<WorkspaceState> = {}): Workspace {
  let state: WorkspaceState = { ...initialWorkspace(), ...initial };
  const listeners = new Set<() => void>();
  const apply = (next: WorkspaceState) => {
    if (next === state) return;
    state = next;
    listeners.forEach((listener) => listener());
  };
  return {
    get: () => state,
    subscribe: (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    setProject: (...a) => apply(transitions.setProject(state, ...a)),
    openBuffer: (...a) => apply(transitions.openBuffer(state, ...a)),
    activate: (...a) => apply(transitions.activate(state, ...a)),
    edit: (...a) => apply(transitions.edit(state, ...a)),
    setText: (...a) => apply(transitions.setText(state, ...a)),
    markSaved: (...a) => apply(transitions.markSaved(state, ...a)),
    reload: (...a) => apply(transitions.reload(state, ...a)),
    acknowledgeDisk: (...a) => apply(transitions.acknowledgeDisk(state, ...a)),
    rename: (...a) => apply(transitions.rename(state, ...a)),
    drop: (...a) => apply(transitions.drop(state, ...a)),
    setStatus: (...a) => apply(transitions.setStatus(state, ...a)),
    setRemark: (...a) => apply(transitions.setRemark(state, ...a)),
    unsay: (...a) => apply(transitions.unsay(state, ...a)),
  };
}

/** The app's workspace. */
export const workspace: Workspace = createWorkspace();

/** Whether `file` is of the app's open project. */
export function inOpenProject(file: ProjectFile): boolean {
  return partsOf(file).rootId === workspace.get().project?.rootId;
}
