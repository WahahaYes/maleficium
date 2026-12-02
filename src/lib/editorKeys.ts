// Editor keys the app owns. CodeMirror's basicSetup binds its search keymap,
// whose bindings open the stock search panel; the app's find is the MUI bar.
// Every table chord with scope `global` or `editor` is the app's: a binding
// here that returns true stops CodeMirror's own handler, while the window
// listener still sees the key and runs the command. Chords scoped outside the
// editor stay with CodeMirror. Find (Ctrl+F, F3, Shift+F3) opens the app's
// bar from inside the editor, and Shift+Ctrl+G is the stock find-previous the
// app does not use.
import type { KeyBinding } from '@codemirror/view';
import { allRows, type Chord } from './commandTable';

/**
 * `key` of `chord` in CodeMirror's key syntax: `Shift-Alt-Mod-` prefixes for
 * the held modifiers (CodeMirror reads them in any order), then the key.
 * `shift: 'any'` has no single form: it is the unshifted one here.
 */
export function editorKey(chord: Chord, key: string): string {
  const prefix = [chord.shift === true && 'Shift', chord.alt && 'Alt', chord.mod && 'Mod']
    .filter((part) => typeof part === 'string')
    .map((part) => `${part}-`)
    .join('');
  return prefix + (key.length === 1 ? key.toLowerCase() : key);
}

function appOwns(chord: Chord): boolean {
  const scope = chord.scope ?? 'global';
  return scope === 'global' || scope === 'editor';
}

/** The keys CodeMirror's bindings for `chord` must not see: each key, and both shift states for `shift: 'any'`. */
function chordEditorKeys(chord: Chord): string[] {
  const keys = [chord.key, ...(chord.also ?? [])];
  const shifts = chord.shift === 'any' ? [false, true] : [chord.shift === true];
  return shifts.flatMap((shift) => keys.map((k) => editorKey({ ...chord, shift }, k)));
}

export function appOwnedEditorKeys(openFindBar: () => void): KeyBinding[] {
  const find = () => {
    openFindBar();
    return true;
  };
  const handWritten: KeyBinding[] = [
    { key: 'Mod-f', run: find },
    { key: 'F3', run: find },
    { key: 'Shift-F3', run: find },
    { key: 'Shift-Mod-g', run: () => true },
  ];
  const taken = new Set(handWritten.map((b) => b.key));
  const fromTable = allRows()
    .flatMap((row) => (row.chord && appOwns(row.chord) ? chordEditorKeys(row.chord) : []))
    .filter((key) => !taken.has(key));
  return [...handWritten, ...[...new Set(fromTable)].map((key) => ({ key, run: () => true }))];
}
