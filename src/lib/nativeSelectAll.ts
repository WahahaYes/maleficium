// nativeSelectAll.ts — the web view's own Select All, on the whole document.
//
// The page holds only the lines near the visible ones, so the Select All of
// the context menu, or of the macOS Edit menu, reaches no others. It starts
// its selection on the editable element itself (`selectstart`). A mouse press
// or a touch in the blank beside the lines does too, so nothing counts while a
// press lasts.

import type { Extension } from '@codemirror/state';
import { ViewPlugin } from '@codemirror/view';

/** Whether a mouse press or a touch is still going on anywhere in the window. */
class Press {
  active = false;
  private readonly listening = new AbortController();

  constructor() {
    const on = <K extends keyof WindowEventMap>(
      types: readonly K[],
      goesOn: (e: WindowEventMap[K]) => boolean,
    ) => {
      for (const type of types) {
        window.addEventListener(type, (e) => (this.active = goesOn(e)), {
          capture: true,
          passive: true,
          signal: this.listening.signal,
        });
      }
    };
    on(['mousedown', 'touchstart'], () => true);
    // The end of a drag and drop, or a release over a frame, sends no mouseup
    // here: the next move without a button tells.
    on(['mouseup', 'mousemove'], (e) => this.active && e.buttons !== 0);
    on(['touchend', 'touchcancel'], (e) => e.touches.length > 0);
    // The menu takes the release of the press that opened it.
    on(['contextmenu'], () => false);
  }

  destroy() {
    this.listening.abort();
  }
}

/** Makes the web view's Select All select the whole document. */
export function nativeSelectAll(): Extension {
  return ViewPlugin.fromClass(Press, {
    eventHandlers: {
      selectstart(e, view) {
        if (this.active || e.target !== view.contentDOM) return false;
        view.dispatch({
          selection: { anchor: 0, head: view.state.doc.length },
          userEvent: 'select',
        });
        return true;
      },
    },
  });
}
