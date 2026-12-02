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
import { relUnder } from './paths';

/** The untitled document's path: a bare name, so it has no folder. */
export const UNTITLED = 'hello.tex';

/** The untitled document's text when it is created. */
export const UNTITLED_TEXT =
  '\\documentclass{article}\n\\begin{document}\nHello Maleficium\n\\end{document}\n';

export interface Project {
  root: string;
  rootId: string;
}

/** What the editor column shows for the active path. */
export type ViewKind = 'text' | 'preview' | 'large';

export interface WorkspaceState {
  project: Project | null;
  /**
   * Every open document by path. The untitled document is the buffer under
   * `UNTITLED`, and is in the map exactly while it is the active document.
   */
  buffers: Map<string, BufferState>;
  active: { path: string; kind: ViewKind };
  /** The status line. */
  status: string;
}

function untitledBuffer(): BufferState {
  return { value: UNTITLED_TEXT, dirty: false, disk: UNTITLED_TEXT, version: 0 };
}

/** Keep the untitled buffer in the map exactly while it is the active document. */
function settle(s: WorkspaceState): WorkspaceState {
  if (s.active.path !== UNTITLED) {
    if (!s.buffers.has(UNTITLED)) return s;
    const buffers = new Map(s.buffers);
    buffers.delete(UNTITLED);
    return { ...s, buffers };
  }
  if (s.buffers.has(UNTITLED) && s.active.kind === 'text') return s;
  const buffers = new Map(s.buffers);
  if (!buffers.has(UNTITLED)) buffers.set(UNTITLED, untitledBuffer());
  return { ...s, buffers, active: { path: UNTITLED, kind: 'text' } };
}

export function initialWorkspace(): WorkspaceState {
  return settle({
    project: null,
    buffers: new Map(),
    active: { path: UNTITLED, kind: 'text' },
    status: 'ready',
  });
}

/** The active document's text; empty for a preview or a large-file placeholder. */
export function activeText(s: WorkspaceState): string {
  return activeBuffer(s)?.value ?? '';
}

/** The active document's buffer; none for a preview or a large-file placeholder. */
export function activeBuffer(s: WorkspaceState): BufferState | undefined {
  return s.active.kind === 'text' ? s.buffers.get(s.active.path) : undefined;
}

/** Project-relative path of a file inside the open project, else null. */
export function relInProject(s: WorkspaceState, abs: string): string | null {
  return s.project ? relUnder(s.project.root, abs) : null;
}

const withBuffers = (s: WorkspaceState, buffers: Map<string, BufferState>): WorkspaceState =>
  buffers === s.buffers ? s : { ...s, buffers };

/** The transitions, each `(state, …args) => state`. */
export const transitions = {
  setProject: (s: WorkspaceState, project: Project | null): WorkspaceState => ({ ...s, project }),

  /** Add the buffer if the path has none, apply the buffer cap, and show it. */
  openBuffer: (s: WorkspaceState, path: string, content: string): WorkspaceState => {
    const buffers = new Map(s.buffers);
    if (!buffers.has(path))
      buffers.set(path, { value: content, dirty: false, disk: content, version: 0 });
    return { ...s, buffers: enforceBufferCap(buffers, path), active: { path, kind: 'text' } };
  },

  /** Show a kept buffer, a preview, or a large-file placeholder. */
  activate: (s: WorkspaceState, path: string, kind: ViewKind = 'text'): WorkspaceState =>
    s.active.path === path && s.active.kind === kind ? s : { ...s, active: { path, kind } },

  /** Edit the active document. */
  edit: (s: WorkspaceState, text: string): WorkspaceState =>
    s.active.kind === 'text' ? withBuffers(s, updateBuffer(s.buffers, s.active.path, text)) : s,

  /** Replace a document's text as an edit: it becomes unsaved. */
  setText: (s: WorkspaceState, path: string, text: string): WorkspaceState =>
    withBuffers(s, updateBuffer(s.buffers, path, text)),

  markSaved: (s: WorkspaceState, path: string): WorkspaceState =>
    withBuffers(s, markBufferSaved(s.buffers, path)),

  /** Replace a document with what is on disk: saved. */
  reload: (s: WorkspaceState, path: string, content: string): WorkspaceState =>
    withBuffers(s, reloadBuffer(s.buffers, path, content)),

  /** Record what the disk holds, keeping the document's text. */
  acknowledgeDisk: (s: WorkspaceState, path: string, content: string): WorkspaceState =>
    withBuffers(s, acknowledgeBuffer(s.buffers, path, content)),

  /** Move a document to a new path, and the view with it when it is showing. */
  rename: (s: WorkspaceState, from: string, to: string): WorkspaceState => {
    const buffers = renameBuffer(s.buffers, from, to);
    const active = s.active.path === from ? { ...s.active, path: to } : s.active;
    return buffers === s.buffers && active === s.active ? s : { ...s, buffers, active };
  },

  /**
   * Close a document. When it was showing, the most recently opened of the
   * rest shows instead, or a fresh untitled document when none is left.
   */
  drop: (s: WorkspaceState, path: string): WorkspaceState => {
    const buffers = dropBuffer(s.buffers, path);
    if (s.active.path !== path) return withBuffers(s, buffers);
    const rest = [...buffers.keys()];
    const next = rest.length > 0 ? rest[rest.length - 1] : UNTITLED;
    return { ...s, buffers, active: { path: next, kind: 'text' } };
  },

  setStatus: (s: WorkspaceState, status: string): WorkspaceState =>
    s.status === status ? s : { ...s, status },

  /** Apply a change to the document map as a whole: the setter shim's way in (workspaceLegacy.ts). */
  mapBuffers: (
    s: WorkspaceState,
    f: (buffers: Map<string, BufferState>) => Map<string, BufferState>,
  ): WorkspaceState => withBuffers(s, f(s.buffers)),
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
  let state = settle({ ...initialWorkspace(), ...initial });
  const listeners = new Set<() => void>();
  const apply = (next: WorkspaceState) => {
    const settled = settle(next);
    if (settled === state) return;
    state = settled;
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
    mapBuffers: (...a) => apply(transitions.mapBuffers(state, ...a)),
  };
}

/** The app's workspace. */
export const workspace: Workspace = createWorkspace();
