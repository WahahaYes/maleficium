import { describe, expect, it } from 'vitest';
import { basicSetup } from 'codemirror';
import { undo } from '@codemirror/commands';
import type { EditorState } from '@codemirror/state';
import { createEditorStates } from './editorStates';
import { fileIn, type ProjectFile } from './projectFile';
import { createWorkspace } from './workspace';

/** A workspace and the editor showing its active file, driven as the view drives them. */
function editor() {
  const ws = createWorkspace();
  const states = createEditorStates(ws);
  let path: ProjectFile | null = null;
  let state: EditorState;
  const text = () => (path && ws.get().buffers.get(path)?.value) ?? '';
  const sync = () => {
    const next = ws.get().active!.path;
    if (path) states.keep(path, state.doc.toString(), state);
    path = next;
    state = states.show(path, text(), basicSetup);
  };
  const apply = (next: EditorState) => {
    state = next;
    ws.edit(state.doc.toString());
  };
  return {
    ws,
    open: (file: ProjectFile, content: string) => {
      ws.openBuffer(file, content);
      sync();
    },
    close: (file: ProjectFile) => {
      ws.drop(file);
      sync();
    },
    type: (insert: string) => {
      const at = state.doc.length;
      apply(state.update({ changes: { from: at, insert }, selection: { anchor: at } }).state);
    },
    undo: () => undo({ state, dispatch: (tr) => apply(tr.state) }),
    text,
    caret: () => state.selection.main.head,
  };
}

const [a, b] = ['a.tex', 'b.tex'].map((rel) => fileIn('p1', rel));

describe('undo across files', () => {
  it('stays in the file that shows, and survives switching away and back', () => {
    const e = editor();
    e.open(a, 'one');
    e.undo();
    expect(e.text()).toBe('one');
    e.type(' more');

    e.open(b, '');
    e.undo();
    expect(e.text()).toBe('');
    e.type('two');

    e.open(a, 'one');
    expect(e.text()).toBe('one more');
    expect(e.caret()).toBe(3);
    e.undo();
    expect(e.text()).toBe('one');
    expect(e.ws.get().buffers.get(b)?.value).toBe('two');
  });

  it('starts afresh when the text changed while another file showed', () => {
    const e = editor();
    e.open(a, 'one');
    e.type(' more');
    e.open(b, 'two');
    e.ws.reload(a, 'from disk');
    e.open(a, '');
    e.undo();
    expect(e.text()).toBe('from disk');
  });

  it('starts afresh in a file closed and opened again, whichever file showed', () => {
    const e = editor();
    e.open(a, 'one');
    e.type('!');
    e.open(b, 'one!');
    e.close(a);
    e.open(a, 'one!');
    e.undo();
    expect(e.text()).toBe('one!');
    e.type('!');
    e.close(a);
    expect(e.text()).toBe('one!');
    e.open(a, 'one!!');
    e.undo();
    expect(e.text()).toBe('one!!');
  });
});
