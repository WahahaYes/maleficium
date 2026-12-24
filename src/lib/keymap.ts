// keymap.ts — keyboard chords.
//
// Every command's chord is data on its row in the command table;
// `chordCommand` matches a key event against the rows and `chordLabel` spells
// a chord for menus. Chords are app-level (window keydown) and must not
// collide with editing keys. `shortcutRows` lists them for the shortcuts
// dialog, by menu path, followed by the gestures that are not commands.

import {
  ROWS,
  SECTIONS,
  allRows,
  type Chord,
  type ChordScope,
  type TableCommandId,
  type TableRow,
} from './commandTable';

function inEditor(t: EventTarget | null): boolean {
  const el = t as { closest?: (selector: string) => unknown } | null;
  return !!el?.closest?.('.cm-editor');
}

/** Whether the key event comes from inside a modal dialog, which owns the keyboard while it is up. */
export function inModal(t: EventTarget | null): boolean {
  const el = t as { closest?: (selector: string) => unknown } | null;
  return !!el?.closest?.('[role="dialog"][aria-modal="true"]');
}

/**
 * A capture-phase keydown listener that keeps a held key to the dialog or menu
 * it was pressed in, or to the window outside them: its repeats reach nothing
 * else once one opens or closes.
 */
export function containHeldKey(): (e: KeyboardEvent) => void {
  let pressedIn: unknown = null;
  return (e) => {
    const el = e.target as { closest?: (selector: string) => unknown } | null;
    const modal = el?.closest?.('.MuiModal-root') ?? null;
    if (!e.repeat) {
      pressedIn = modal;
    } else if (modal !== pressedIn) {
      e.preventDefault();
      e.stopPropagation();
    }
  };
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

/** The keyboard convention chord labels follow. */
export type Platform = 'mac' | 'other';

let platformMemo: Platform | undefined;

/** The platform of this machine, read from `navigator.platform` once; `other` without a navigator. */
export function currentPlatform(): Platform {
  platformMemo ??=
    typeof navigator !== 'undefined' && navigator.platform.startsWith('Mac') ? 'mac' : 'other';
  return platformMemo;
}

const MAC_ARROWS: Readonly<Record<string, string>> = {
  ArrowRight: '→',
  ArrowLeft: '←',
  ArrowUp: '↑',
  ArrowDown: '↓',
};

/**
 * A chord as menus show it: `Ctrl+Shift+P` on other platforms, `⇧⌘P` on a
 * Mac (modifiers in Apple's order: Control, Option, Shift, Command).
 */
export function chordLabel(chord: Chord, platform: Platform = currentPlatform()): string {
  if (platform === 'mac') {
    const key =
      MAC_ARROWS[chord.key] ?? (chord.key.length === 1 ? chord.key.toUpperCase() : chord.key);
    return `${chord.alt ? '⌥' : ''}${chord.shift === true ? '⇧' : ''}${chord.mod ? '⌘' : ''}${key}`;
  }
  const key = chord.key.length === 1 ? chord.key.toUpperCase() : chord.key.replace(/^Arrow/, '');
  return [chord.mod && 'Ctrl', chord.shift === true && 'Shift', chord.alt && 'Alt', key]
    .filter((part) => typeof part === 'string')
    .join('+');
}

/** One line of the shortcuts list. */
export interface ShortcutRow {
  label: string;
  keys: string;
}

/**
 * Gestures the shortcuts list shows that are not commands. Buffer cycling
 * takes Ctrl on a Mac too, since Cmd+Tab is the system's app switcher; the
 * definition click takes Cmd there.
 */
export function gestures(platform: Platform = currentPlatform()): ShortcutRow[] {
  const mac = platform === 'mac';
  return [
    { label: 'Next open file', keys: mac ? '⌃Tab' : 'Ctrl+Tab' },
    { label: 'Previous open file', keys: mac ? '⌃⇧Tab' : 'Ctrl+Shift+Tab' },
    { label: 'Go to Definition', keys: mac ? '⌘click' : 'Ctrl+click' },
    { label: 'SyncTeX: PDF → editor', keys: 'Click the PDF' },
    { label: 'Resize panes (splitter focused)', keys: '← / →' },
  ];
}

/** A row's label as text; only rows with a chord or a chorded child are asked. */
function fixedLabel(row: TableRow): string {
  if (typeof row.label === 'string') return row.label;
  throw new Error(`${row.id} has a chord or a chorded child but a computed label`);
}

/**
 * Every command with a chord, in table order, named by its menu path
 * (`View › Zoom › Zoom In`), then the gestures.
 */
export function shortcutRows(platform: Platform = currentPlatform()): ShortcutRow[] {
  const sectionTitle = new Map<string, string>(SECTIONS);
  const out: ShortcutRow[] = [];
  const walk = (rows: readonly TableRow[], parents: readonly TableRow[]) => {
    for (const row of rows) {
      if (row.chord) {
        const path = [
          sectionTitle.get(row.section) ?? row.section,
          ...[...parents, row].map(fixedLabel),
        ];
        out.push({ label: path.join(' › '), keys: chordLabel(row.chord, platform) });
      }
      if (row.children) walk(row.children, [...parents, row]);
    }
  };
  walk(ROWS, []);
  return [...out, ...gestures(platform)];
}

export function isTextTarget(t: EventTarget | null): boolean {
  const el = t as { tagName?: string; isContentEditable?: boolean } | null;
  if (!el) return false;
  return (
    el.isContentEditable === true || ['INPUT', 'TEXTAREA', 'SELECT'].includes(el.tagName ?? '')
  );
}
