// editorStates.ts — the editor state of each open file that is not showing:
// its undo history and its caret.

import { EditorState, StateEffect, type Extension } from '@codemirror/state';
import type { ProjectFile } from './projectFile';
import { workspace, type Workspace } from './workspace';

/** The kept states of the files open in `files`; closing a file drops its state. */
export function createEditorStates(files: Pick<Workspace, 'get' | 'subscribe'>) {
  const kept = new Map<ProjectFile, { value: string; state: EditorState }>();
  const isOpen = (path: ProjectFile) => files.get().buffers.has(path);
  files.subscribe(() => {
    for (const path of kept.keys()) if (!isOpen(path)) kept.delete(path);
  });
  return {
    /** Keep the state of a file that stops showing; `value` is its text. */
    keep: (path: ProjectFile, value: string, state: EditorState) => {
      if (isOpen(path)) kept.set(path, { value, state });
    },
    /**
     * The state to show a file with: the kept one when its text is still
     * `value`, else a new one with nothing to undo. It gets `extensions`, then
     * `effects`.
     */
    show: (
      path: ProjectFile,
      value: string,
      extensions: Extension,
      effects: StateEffect<unknown>[] = [],
    ): EditorState => {
      const last = kept.get(path);
      const state = last?.value === value ? last.state : EditorState.create({ doc: value });
      return state.update({ effects: [StateEffect.reconfigure.of(extensions), ...effects] }).state;
    },
  };
}

/** The app's kept editor states. */
export const editorStates = createEditorStates(workspace);
