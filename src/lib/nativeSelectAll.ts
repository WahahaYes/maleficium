// nativeSelectAll.ts — the web view's own Select All, on the whole document.
//
// The page holds only the lines near the visible ones, so the Select All of
// the context menu, or of the macOS Edit menu, reaches no others. It starts
// its selection on the editable element itself (`selectstart`); a selection
// made with the pointer starts on what is under it.

import type { Extension } from '@codemirror/state';
import { EditorView } from '@codemirror/view';

/** Makes the web view's Select All select the whole document. */
export function nativeSelectAll(): Extension {
  // Between a press that is not a plain left click and its context menu or
  // release. Such a press also starts a selection, on the editable element
  // itself where there is no line under the pointer.
  let pressed = false;
  const released = () => {
    pressed = false;
  };
  return [
    EditorView.domEventObservers({
      mousedown: (e) => {
        pressed = e.button !== 0 || e.ctrlKey;
      },
      mouseup: released,
      contextmenu: released,
    }),
    EditorView.domEventHandlers({
      selectstart: (e, view) => {
        if (pressed || e.target !== view.contentDOM) return false;
        view.dispatch({
          selection: { anchor: 0, head: view.state.doc.length },
          userEvent: 'select',
        });
        return true;
      },
    }),
  ];
}
