// keymap.ts — keyboard chords.
//
// Every command's chord is data on its row in the command table;
// `chordCommand` matches a key event against the rows and `chordLabel` spells
// a chord for menus. Chords are app-level (window keydown) and must not
// collide with editing keys. The matchers below `chordLabel` and `KEYMAP`
// (the shortcuts dialog's list) are older paths for the same chords.

import { allRows, type Chord, type ChordScope, type TableCommandId } from './commandTable';

export interface KeyChord {
  id: string;
  label: string;
  /** e.g. "Ctrl+R". Display only. */
  keys: string;
}

export const KEYMAP: KeyChord[] = [
  { id: 'compile', label: 'Compile', keys: 'Ctrl+R' },
  { id: 'save', label: 'Save', keys: 'Ctrl+S' },
  { id: 'open-project', label: 'Open Project…', keys: 'Ctrl+O' },
  { id: 'close-file', label: 'Close File', keys: 'Ctrl+W' },
  { id: 'toggle-tree', label: 'Toggle file tree', keys: 'Ctrl+B' },
  { id: 'next-buffer', label: 'Next open file', keys: 'Ctrl+Tab' },
  { id: 'prev-buffer', label: 'Previous open file', keys: 'Ctrl+Shift+Tab' },
  { id: 'forward-sync', label: 'SyncTeX: editor → PDF', keys: 'Ctrl+Alt+J' },
  { id: 'find', label: 'Find in File', keys: 'Ctrl+F' },
  { id: 'find-in-project', label: 'Find in Project', keys: 'Ctrl+Shift+F' },
  { id: 'inverse-sync', label: 'SyncTeX: PDF → editor (click PDF)', keys: 'Click' },
  { id: 'resize-pane', label: 'Resize editor/preview (splitter focused)', keys: '← / →' },
  { id: 'select-all', label: 'Select All', keys: 'Ctrl+A' },
  { id: 'expand-selection', label: 'Expand Selection', keys: 'Shift+Alt+Right' },
  { id: 'shrink-selection', label: 'Shrink Selection', keys: 'Shift+Alt+Left' },
  { id: 'go-to-line', label: 'Go to Line…', keys: 'Ctrl+G' },
  { id: 'go-to-definition', label: 'Go to Definition (or Ctrl+click)', keys: 'F12' },
  { id: 'file-history', label: 'File History…', keys: 'Ctrl+H' },
  { id: 'quick-open', label: 'Go to File…', keys: 'Ctrl+P' },
  { id: 'command-palette', label: 'Command Palette…', keys: 'Ctrl+Shift+P' },
  { id: 'zoom-in', label: 'Zoom preview in', keys: 'Ctrl+=' },
  { id: 'zoom-out', label: 'Zoom preview out', keys: 'Ctrl+-' },
  { id: 'zoom-fit-width', label: 'Fit preview to width', keys: 'Ctrl+0' },
  { id: 'shortcuts', label: 'This shortcuts list (outside a text field)', keys: '?' },
];

function inEditor(t: EventTarget | null): boolean {
  const el = t as { closest?: (selector: string) => unknown } | null;
  return !!el?.closest?.('.cm-editor');
}

function inScope(scope: ChordScope, t: EventTarget | null): boolean {
  switch (scope) {
    case 'global':
      return true;
    case 'editor':
      return inEditor(t);
    case 'outside-editor':
      return !inEditor(t);
    case 'outside-text':
      return !inEditor(t) && !isTextTarget(t);
    default: {
      const _exhaustive: never = scope;
      return _exhaustive;
    }
  }
}

function matchesChord(chord: Chord, e: KeyboardEvent): boolean {
  const key = e.key.toLowerCase();
  if (![chord.key, ...(chord.also ?? [])].some((k) => k.toLowerCase() === key)) return false;
  if ((e.ctrlKey || e.metaKey) !== (chord.mod ?? false)) return false;
  if (e.altKey !== (chord.alt ?? false)) return false;
  if (chord.shift !== 'any' && e.shiftKey !== (chord.shift ?? false)) return false;
  return inScope(chord.scope ?? 'global', e.target);
}

/** The command whose chord the key event is, or null. */
export function chordCommand(e: KeyboardEvent): TableCommandId | null {
  return allRows().find((row) => row.chord && matchesChord(row.chord, e))?.id ?? null;
}

/** A chord as menus show it: `Ctrl+Shift+P`. */
export function chordLabel(chord: Chord): string {
  const key = chord.key.length === 1 ? chord.key.toUpperCase() : chord.key.replace(/^Arrow/, '');
  return [chord.mod && 'Ctrl', chord.shift === true && 'Shift', chord.alt && 'Alt', key]
    .filter((part) => typeof part === 'string')
    .join('+');
}

export function matchesCompile(e: KeyboardEvent): boolean {
  return (e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === 'r';
}

/** `?` opens the shortcuts list, except while typing: in the editor or any
 *  text field it stays a question mark. */
export function matchesShortcutsKey(e: KeyboardEvent): boolean {
  return e.key === '?' && !e.ctrlKey && !e.metaKey && !e.altKey && !isTextTarget(e.target);
}

function isTextTarget(t: EventTarget | null): boolean {
  const el = t as { tagName?: string; isContentEditable?: boolean } | null;
  if (!el) return false;
  return (
    el.isContentEditable === true || ['INPUT', 'TEXTAREA', 'SELECT'].includes(el.tagName ?? '')
  );
}

export function matchesGoToDefinition(e: KeyboardEvent): boolean {
  return e.key === 'F12' && !e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey;
}

export function matchesForwardSync(e: KeyboardEvent): boolean {
  return (e.ctrlKey || e.metaKey) && e.altKey && !e.shiftKey && e.key.toLowerCase() === 'j';
}

/** Preview zoom chords: Ctrl+= (or Ctrl++) in, Ctrl+- out, Ctrl+0 fit width. */
export function zoomChord(e: KeyboardEvent): 'in' | 'out' | 'fit-width' | null {
  if (!(e.ctrlKey || e.metaKey) || e.altKey) return null;
  if (e.key === '=' || e.key === '+') return 'in';
  if (e.key === '-' || e.key === '_') return 'out';
  if (e.key === '0' && !e.shiftKey) return 'fit-width';
  return null;
}

export type MenuChordId =
  | 'history.show'
  | 'view.command-palette'
  | 'selection.select-all'
  | 'selection.expand'
  | 'selection.shrink'
  | 'selection.go-to-line'
  | 'edit.find'
  | 'search.find-in-project';

/**
 * Chords of the menu commands not yet in the command table: the registry
 * id, or null. Inside the editor, Ctrl+A and
 * Ctrl+F stay with CodeMirror (same behavior as the menu command), so they
 * are claimed only when focus is outside it. Ctrl+A also stays with a text
 * field, where it selects that field's text.
 */
export function menuChordId(e: KeyboardEvent): MenuChordId | null {
  const mod = e.ctrlKey || e.metaKey;
  const t = e.target;
  const editor = inEditor(t);
  // Expand and shrink take Shift+Alt with an arrow and no Ctrl, in the editor
  // only: elsewhere the keys stay with the focused field.
  const arrow = e.key === 'ArrowRight' || e.key === 'ArrowLeft';
  if (editor && e.shiftKey && e.altKey && !mod && arrow) {
    return e.key === 'ArrowRight' ? 'selection.expand' : 'selection.shrink';
  }
  if (!mod || e.altKey) return null;
  const k = e.key.toLowerCase();
  if (k === 'g' && !e.shiftKey) return 'selection.go-to-line';
  if (k === 'h' && !e.shiftKey) return 'history.show';
  if (k === 'p' && e.shiftKey) return 'view.command-palette';
  if (k === 'a' && !e.shiftKey && !editor && !isTextTarget(t)) return 'selection.select-all';
  if (k === 'f' && !e.shiftKey && !editor) return 'edit.find';
  if (k === 'f' && e.shiftKey) return 'search.find-in-project';
  return null;
}

export function matchesMenuChord(e: KeyboardEvent): boolean {
  return menuChordId(e) != null;
}
