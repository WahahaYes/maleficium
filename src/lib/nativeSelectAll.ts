// nativeSelectAll.ts — the web view's own Select All, on the whole document.
//
// The page holds only the lines near the visible ones, so the Select All of
// the context menu, or of the macOS Edit menu, reaches no others. It starts
// its selection on the editable element itself (`selectstart`). A mouse press
// or a tap in the blank beside the lines does too, so nothing counts while a
// press lasts.

import type { Extension } from '@codemirror/state';
import { ViewPlugin } from '@codemirror/view';

/** Whether a mouse press, or the one a tap makes, is still going on anywhere in the window. */
class Press {
  active = false;
  private readonly listening = new AbortController();

  constructor() {
    const on = (
      type: 'mousedown' | 'mouseup' | 'mousemove' | 'contextmenu',
      heard: (e: MouseEvent) => void,
    ) => window.addEventListener(type, heard, { capture: true, signal: this.listening.signal });
    const ended = (e: MouseEvent) => {
      if (e.buttons === 0) this.active = false;
    };
    on('mousedown', () => {
      this.active = true;
    });
    on('mouseup', ended);
    // The end of a drag and drop, or a release over a frame, sends no mouseup here.
    on('mousemove', ended);
    // The menu takes the release of the press that opened it.
    on('contextmenu', () => {
      this.active = false;
    });
  }

  destroy() {
    this.listening.abort();
  }
}

/**
 * Makes the web view's Select All select the whole document. It adds nothing
 * in Chromium (WebView2), whose Select All CodeMirror already widens itself.
 */
export function nativeSelectAll(): Extension {
  if (/Chrome\//.test(navigator.userAgent)) return [];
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
