// workspace.ts — what is open: the project, the documents and the one
// showing. A plain store outside React; components read it through
// `useWorkspace` and async code reads `workspace.get()`.
//
// State is immutable: an action replaces the fields it changes. Each action is
// a whole user-level change.

import {
  acknowledgeDisk,
  dropBuffer,
  enforceBufferCap,
  markSaved,
  reloadBuffer,
  sawDisk,
  renameBuffer,
  updateBuffer,
  type BufferState,
} from './buffers';
import type { FileEntry, TrashEntry } from './generated/api';
import { partsOf, type ProjectFile } from './projectFile';

export interface Project {
  /** Its folder on disk. */
  root: string;
  rootId: string;
}

/** The file tree as it was last listed. */
export interface Tree {
  /** The folders that are open, but for the project's own. */
  open: ReadonlySet<ProjectFile>;
  /** What the project's folder and each open one hold. */
  listed: ReadonlyMap<ProjectFile, FileEntry[]>;
  /** The deleted files that can be brought back, the last deleted first. */
  deleted: TrashEntry[];
}

const NO_TREE: Tree = { open: new Set(), listed: new Map(), deleted: [] };

/** What the editor column shows for the active path. */
type ViewKind = 'text' | 'preview' | 'large';

export interface WorkspaceState {
  project: Project | null;
  tree: Tree;
  /** Every open document. */
  buffers: Map<ProjectFile, BufferState>;
  /**
   * The document showing; null when none is open. With `fellBack` it shows
   * because another one closed: the user did not open it.
   */
  active: { path: ProjectFile; kind: ViewKind; fellBack?: true } | null;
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

let state: WorkspaceState = {
  project: null,
  tree: NO_TREE,
  buffers: new Map(),
  active: null,
};
const listeners = new Set<() => void>();

function apply(next: WorkspaceState): void {
  if (next === state) return;
  state = next;
  listeners.forEach((listener) => listener());
}

function applyBuffers(buffers: Map<ProjectFile, BufferState>): void {
  if (buffers !== state.buffers) apply({ ...state, buffers });
}

/** The app's workspace. */
export const workspace = {
  get: () => state,
  subscribe: (listener: () => void) => {
    listeners.add(listener);
    return () => listeners.delete(listener);
  },

  /** Open a project; nothing of another one stays on show. */
  setProject: (project: Project) => apply({ ...state, project, tree: NO_TREE, active: null }),

  setTree: (tree: Partial<Tree>) => apply({ ...state, tree: { ...state.tree, ...tree } }),

  /** Add the buffer if the path has none, apply the buffer cap, and show it. */
  openBuffer: (path: ProjectFile, content: string) => {
    const buffers = new Map(state.buffers);
    if (!buffers.has(path))
      buffers.set(path, { value: content, dirty: false, disk: content, version: 0 });
    apply({ ...state, buffers: enforceBufferCap(buffers, path), active: { path, kind: 'text' } });
  },

  /** Show a kept buffer, a preview, or a large-file placeholder. */
  activate: (path: ProjectFile, kind: ViewKind = 'text') => {
    const { active } = state;
    if (active?.path !== path || active.kind !== kind || active.fellBack)
      apply({ ...state, active: { path, kind } });
  },

  /** Edit the active document. */
  edit: (text: string) => {
    if (state.active?.kind === 'text')
      applyBuffers(updateBuffer(state.buffers, state.active.path, text));
  },

  /** Record a save of `text`: a document edited since then stays unsaved. */
  markSaved: (path: ProjectFile, text: string) =>
    applyBuffers(markSaved(state.buffers, path, text)),

  /** Replace a document with what is on disk: saved. */
  reload: (path: ProjectFile, content: string) =>
    applyBuffers(reloadBuffer(state.buffers, path, content)),

  /** Take what the disk holds into a document, or note their conflict. */
  sawDisk: (path: ProjectFile, content: string) =>
    applyBuffers(sawDisk(state.buffers, path, content)),

  /** Record what the disk holds, keeping the document's text. */
  acknowledgeDisk: (path: ProjectFile, content: string) =>
    applyBuffers(acknowledgeDisk(state.buffers, path, content)),

  /** Move a document to a new path, and the view with it when it is showing. */
  rename: (from: ProjectFile, to: ProjectFile) => {
    const buffers = renameBuffer(state.buffers, from, to);
    const active = state.active?.path === from ? { ...state.active, path: to } : state.active;
    if (buffers !== state.buffers || active !== state.active) apply({ ...state, buffers, active });
  },

  /**
   * Close a document. When it was showing, the most recently opened of the
   * rest shows instead, or nothing when none is left.
   */
  drop: (path: ProjectFile) => {
    const buffers = dropBuffer(state.buffers, path);
    if (state.active?.path !== path) return applyBuffers(buffers);
    const last = [...buffers.keys()].pop();
    apply({
      ...state,
      buffers,
      active: last === undefined ? null : { path: last, kind: 'text', fellBack: true },
    });
  },
};

/** Whether `file` is of the app's open project. */
export function inOpenProject(file: ProjectFile): boolean {
  return partsOf(file).rootId === workspace.get().project?.rootId;
}
