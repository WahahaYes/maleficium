// EditorViewport.tsx — CodeMirror 6 viewport editor.
//
// Renders only the visible lines, so cost does not grow with document
// length. Memoized: callers pass stable props (useCallback).

import { memo, useCallback, useEffect, useEffectEvent, useRef, useState } from 'react';
import { useLatest } from '../hooks/useLatest';
import Box from '@mui/material/Box';
import Paper from '@mui/material/Paper';
import { useTheme } from '@mui/material/styles';
import { EditorView, basicSetup } from 'codemirror';
import { hoverTooltip, keymap } from '@codemirror/view';
import { Compartment, EditorSelection, Prec, type Extension, type Text } from '@codemirror/state';
import { getSearchQuery, search, setSearchQuery } from '@codemirror/search';
import type { ProjectFile } from '../lib/projectFile';
import type { BufferState } from '../lib/buffers';
import { editorStates } from '../lib/editorStates';
import { externalSync, hasUserEdit } from '../lib/editorSync';
import { appOwnedEditorKeys } from '../lib/editorKeys';
import { texMode } from '../lib/texMode';
import { editorTheme } from '../lib/editorTheme';
import { mathPreview } from '../lib/mathPreview';
import { nativeSelectAll } from '../lib/nativeSelectAll';
import type { DefinitionBridge } from '../hooks/useNavigation';
import type { EditorPlace } from '../lib/project-index';
import FindBar from './FindBar';

function placeAt(doc: Text, pos: number): EditorPlace {
  const line = doc.lineAt(pos);
  return { line: line.number, col: pos - line.from, text: doc.toString() };
}

/** The text of `doc` with the line ends of `before`, as its first line has them. */
function textLike(before: string, doc: Text): string {
  return doc.sliceString(0, doc.length, /\r?\n/.exec(before)?.[0]);
}

/**
 * The line jump and the search hit last shown. The editor unmounts for an image
 * or a large file, and does not show them again when it comes back.
 */
const revealed: { line?: number; flashKey: number; select?: number } = { flashKey: 0 };

/** Moves the keyboard to the editor, with its selection. */
function focusEditor(view: EditorView) {
  // WebKit drops the page's selection as focus goes to a menu's button, and says
  // so only later. A view that has not heard takes its selection to be in place.
  document.dispatchEvent(new Event('selectionchange'));
  view.focus();
}

/**
 * `focusEditor` for an effect. An open dialog stops watching the focus while the
 * effects of a render run, so this waits for them: then the dialog takes it back,
 * and what had the focus in it gets it again.
 */
function focusEditorAfterEffects(view: EditorView) {
  queueMicrotask(() => {
    if (!view.dom.isConnected) return;
    const before = document.activeElement;
    focusEditor(view);
    // Not view.hasFocus, which is false in a window behind another.
    const taken = document.activeElement !== view.contentDOM;
    if (taken && before instanceof HTMLElement) before.focus();
  });
}

export interface EditorViewportProps {
  value: string;
  onChange: (v: string) => void;
  onSave: () => void;
  line?: number;
  /** Bumped by inverse SyncTeX: flashes the revealed line amber 1.4s. */
  flashKey?: number;
  /** Select a range (1-based line, UTF-16 column and length) once per key. */
  select?: { line: number; col: number; len: number; key: number };
}

/** Minimal viewport bridge: selection ops + caret line + click hook. */
export interface EditorViewportHandle {
  selectAll: () => void;
  expandSelection: () => void;
  shrinkSelection: () => void;
  goToLine: (line: number) => void;
  /** Open the in-file find panel. */
  openFind: () => void;
  /** The caret's place in the document. */
  caretAt: () => EditorPlace | null;
  /** Current caret line (1-based) — drives double-click forward SyncTeX. */
  caretLine: () => number;
}

function EditorViewport({
  value,
  onChange,
  onSave,
  line,
  flashKey,
  select,
  viewportRef,
  onDoubleClick,
  filePath,
  buffer,
  fontSize,
  definition,
}: EditorViewportProps & {
  /** Drives select-all/expand/shrink/goto on the live view. */
  viewportRef?: React.MutableRefObject<EditorViewportHandle | null>;
  /** Double-click file + line for forward SyncTeX. */
  onDoubleClick?: (file: ProjectFile, line: number) => void;
  /** The file in the viewport (captured at click time). */
  filePath: ProjectFile;
  /** That file's buffer; a rename moves it to the new path. */
  buffer?: BufferState;
  /** The text's size, in px. */
  fontSize: number;
  /** Definitions: hover text for a line + column, and Ctrl+click to go there. */
  definition?: DefinitionBridge;
}) {
  const hostRef = useRef<HTMLDivElement>(null);
  const viewRef = useRef<EditorView | null>(null);
  const fontSizeRef = useLatest(fontSize);
  const definitionRef = useLatest(definition);
  // The file and handler at click time, not when the view was built.
  const onEditorDoubleClick = useEffectEvent((line: number) => onDoubleClick?.(filePath, line));
  // Last value sent downstream. Keystrokes update it synchronously in the
  // updateListener so an echo-back never triggers a full-doc replace.
  const lastSentRef = useRef(value);
  // The file the view holds, which lags the props until the sync effect runs.
  const shownRef = useRef({ path: filePath, buffer });
  const extensionsRef = useRef<Extension>([]);
  const onChangeRef = useLatest(onChange);
  const onSaveRef = useLatest(onSave);
  const muiTheme = useTheme();
  const muiThemeRef = useLatest(muiTheme);
  // Theme compartment: text size + tokens restyle the live view on mode flip.
  const [themeCompartment] = useState(() => new Compartment());
  // MUI find bar state: opened by Ctrl+F or the menu, seeded from selection.
  const [findOpen, setFindOpen] = useState(false);
  const [findSeed, setFindSeed] = useState('');
  const [findKey, setFindKey] = useState(0);
  const viewOf = useCallback(() => viewRef.current, []);
  const doOpenFind = useCallback(() => {
    const view = viewRef.current;
    let seed = '';
    if (view) {
      const sel = view.state.selection.main;
      if (!sel.empty && sel.to - sel.from <= 100) {
        seed = view.state.sliceDoc(sel.from, sel.to);
      }
    }
    setFindSeed(seed);
    setFindKey((k) => k + 1);
    setFindOpen(true);
  }, []);

  useEffect(() => {
    if (!hostRef.current) return;
    const t0 = performance.now();
    extensionsRef.current = [
      basicSetup,
      texMode,
      // Wrap long lines instead of horizontal scroll.
      EditorView.lineWrapping,
      // In-file find uses the MUI bar below, never the stock panel.
      search(),
      Prec.highest(keymap.of(appOwnedEditorKeys(doOpenFind))),
      // Hover a reference, macro or input: where it is defined.
      hoverTooltip(async (view, pos) => {
        const hover = definitionRef.current?.hover;
        if (!hover) return null;
        const text = await hover(placeAt(view.state.doc, pos));
        if (!text) return null;
        return {
          pos,
          above: true,
          create: () => {
            const dom = document.createElement('div');
            dom.className = 'cm-definition-hover';
            dom.style.whiteSpace = 'pre-wrap';
            dom.style.maxWidth = '60ch';
            dom.style.padding = '2px 6px';
            dom.textContent = text;
            return { dom };
          },
        };
      }),
      // Caret in a formula: the formula rendered above it.
      mathPreview({
        macros: () => definitionRef.current?.macros() ?? Promise.resolve([]),
        errorColor: () => muiThemeRef.current.palette.error.main,
      }),
      nativeSelectAll(),
      themeCompartment.of(editorTheme(fontSizeRef.current, muiTheme)),
      EditorView.updateListener.of((u) => {
        if (hasUserEdit(u.transactions)) {
          lastSentRef.current = textLike(lastSentRef.current, u.state.doc);
          onChangeRef.current(lastSentRef.current);
        }
      }),
      EditorView.domEventHandlers({
        keydown: (e) => {
          if ((e.ctrlKey || e.metaKey) && e.key === 's') {
            e.preventDefault();
            onSaveRef.current();
            return true;
          }
          return false;
        },
        // Double-click = forward SyncTeX from the caret line; single click
        // stays caret-only. The file is captured at click time (state may
        // lag the visible buffer after a fast file switch + double-click).
        // Ctrl+click = go to definition of what was clicked.
        mousedown: (e, view) => {
          if (!(e.ctrlKey || e.metaKey) || !definitionRef.current) return false;
          const pos = view.posAtCoords({ x: e.clientX, y: e.clientY });
          if (pos == null) return false;
          e.preventDefault();
          definitionRef.current.go(placeAt(view.state.doc, pos));
          return true;
        },
        dblclick: (_e, view) => {
          try {
            const head = view.state.selection.main.head;
            onEditorDoubleClick(view.state.doc.lineAt(head).number);
          } catch {
            /* no selection — ignore */
          }
          return false;
        },
      }),
    ];
    const state = editorStates.show(filePath, value, extensionsRef.current);
    shownRef.current = { path: filePath, buffer };
    lastSentRef.current = value;
    // Where the caret was left.
    const scrollTo = EditorView.scrollIntoView(state.selection.main.head, { y: 'center' });
    const view = new EditorView({ state, scrollTo, parent: hostRef.current });
    viewRef.current = view;
    const dt = Math.round(performance.now() - t0);
    if (value.length > 1_000_000) {
      console.timeLog?.(
        'editor',
        `editor render ${(value.length / 1_048_576).toFixed(1)}MB file in ${dt}ms`,
      );
    }
    return () => {
      editorStates.keep(shownRef.current.path, lastSentRef.current, view.state);
      view.destroy();
      viewRef.current = null;
    };
    // Mount once; external value/line sync below.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Restyle the live view when the text size or app theme changes (mode flip).
  useEffect(() => {
    viewRef.current?.dispatch({
      effects: themeCompartment.reconfigure(editorTheme(fontSize, muiTheme)),
    });
  }, [muiTheme, fontSize, themeCompartment]);

  // File switch: each file has its own state, so undo stays in the file. The
  // theme and the find query belong to the view and carry over. A rename moves
  // the same buffer to a new path, and the view keeps its state.
  // External value sync (reload / restore / replace): an undoable change,
  // guarded by the last-sent value so typing never resets the cursor.
  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    const shown = shownRef.current;
    shownRef.current = { path: filePath, buffer };
    if (shown.path !== filePath && shown.buffer !== buffer) {
      editorStates.keep(shown.path, lastSentRef.current, view.state);
      lastSentRef.current = value;
      view.setState(
        editorStates.show(filePath, value, extensionsRef.current, [
          themeCompartment.reconfigure(editorTheme(fontSizeRef.current, muiThemeRef.current)),
          setSearchQuery.of(getSearchQuery(view.state)),
        ]),
      );
      return;
    }
    if (lastSentRef.current === value) return;
    lastSentRef.current = value;
    const cur = view.state.doc.toString();
    if (cur !== value) {
      view.dispatch({
        changes: { from: 0, to: cur.length, insert: value },
        annotations: externalSync.of(true),
      });
    }
  }, [value, filePath, buffer, fontSizeRef, muiThemeRef, themeCompartment]);

  // Range reveal (a search hit): applied once per key, after the value sync
  // above has loaded the file it belongs to.
  useEffect(() => {
    const view = viewRef.current;
    if (!view || !select || revealed.select === select.key) return;
    revealed.select = select.key;
    try {
      const ln = view.state.doc.line(Math.min(Math.max(1, select.line), view.state.doc.lines));
      const from = Math.min(ln.from + select.col, ln.to);
      const to = Math.min(from + select.len, view.state.doc.length);
      view.dispatch({ selection: { anchor: from, head: to }, scrollIntoView: true });
      focusEditorAfterEffects(view);
    } catch {
      /* the document changed under the hit — ignore */
    }
  }, [select, value]);

  // Line reveal + amber flash on flashKey.
  useEffect(() => {
    const view = viewRef.current;
    if (!view || line == null || line < 1) return;
    const flash = flashKey !== undefined && flashKey !== revealed.flashKey;
    if (line === revealed.line && !flash) return;
    revealed.line = line;
    try {
      const ln = view.state.doc.line(Math.min(line, view.state.doc.lines));
      view.dispatch({ selection: { anchor: ln.from }, scrollIntoView: true });
      focusEditorAfterEffects(view);
    } catch {
      /* line out of range — ignore */
    }
    if (flash) {
      revealed.flashKey = flashKey;
      const dom = view.domAtPos(
        Math.min(line, view.state.doc.lines) >= 1
          ? (() => {
              try {
                return view.state.doc.line(Math.min(line, view.state.doc.lines)).from;
              } catch {
                // The document shrank under the request: reveal the top.
                return 0;
              }
            })()
          : 0,
      );
      const el = (
        dom?.node instanceof HTMLElement ? dom.node : dom?.node?.parentElement
      ) as HTMLElement | null;
      const lineEl = el?.closest?.('.cm-line') as HTMLElement | null;
      if (lineEl) {
        lineEl.classList.add('cm-synctex-flash');
        setTimeout(() => lineEl.classList.remove('cm-synctex-flash'), 1400);
      }
    }
  }, [line, flashKey]);

  // Viewport bridge drives the live view (no-ops unmounted).
  useEffect(() => {
    if (!viewportRef) return;
    const stepOut = (dir: 1 | -1) => {
      const view = viewRef.current;
      if (!view) return;
      const sel = view.state.selection.main;
      const line = view.state.doc.lineAt(sel.head);
      const target = view.state.doc.line(
        Math.min(view.state.doc.lines, Math.max(1, line.number + dir)),
      );
      view.dispatch({
        selection: EditorSelection.range(sel.anchor, dir > 0 ? target.to : target.from),
        scrollIntoView: true,
      });
      focusEditor(view);
    };
    viewportRef.current = {
      selectAll: () => {
        const view = viewRef.current;
        if (!view) return;
        view.dispatch({
          selection: { anchor: 0, head: view.state.doc.length },
          scrollIntoView: true,
        });
        focusEditor(view);
      },
      expandSelection: () => stepOut(1),
      shrinkSelection: () => stepOut(-1),
      goToLine: (n: number) => {
        const view = viewRef.current;
        if (!view) return;
        try {
          const ln = view.state.doc.line(Math.min(Math.max(1, n), view.state.doc.lines));
          // Centered, so the line lands with its context around it.
          view.dispatch({
            selection: { anchor: ln.from },
            effects: EditorView.scrollIntoView(ln.from, { y: 'center' }),
          });
          focusEditor(view);
        } catch {
          /* out of range — ignore */
        }
      },
      caretAt: () => {
        const view = viewRef.current;
        if (!view) return null;
        return placeAt(view.state.doc, view.state.selection.main.head);
      },
      openFind: () => {
        doOpenFind();
      },
      caretLine: () => {
        const view = viewRef.current;
        if (!view) return 1;
        try {
          return view.state.doc.lineAt(view.state.selection.main.head).number;
        } catch {
          // Selection outside a document mid-replace: report line 1.
          return 1;
        }
      },
    };
    return () => {
      viewportRef.current = null;
    };
  }, [viewportRef, doOpenFind]);

  return (
    <Box sx={{ display: 'flex', flexDirection: 'column', height: '100%', minHeight: 0 }}>
      <Paper
        elevation={0}
        sx={{
          p: 1,
          fontSize: 14,
          overflow: 'auto',
          border: 1,
          borderColor: 'divider',
          flex: 1,
          minHeight: 0,
        }}
      >
        <div ref={hostRef} />
      </Paper>
      {findOpen ? (
        <FindBar
          key={findKey}
          viewOf={viewOf}
          seed={findSeed}
          fontSizePx={Math.max(10, fontSize - 2)}
          onClose={() => setFindOpen(false)}
        />
      ) : null}
    </Box>
  );
}

export default memo(EditorViewport);
