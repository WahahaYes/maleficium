// appearance.ts — appearance prefs shape and defaults.
//
// One object describes the look: the settings dialog edits it and the theme
// factory consumes it.

import { typeScale, type ThemeMode } from './theme';
import { readPref, writePref } from './prefs';

export interface AppearancePrefs {
  /** Of the default theme. */
  mode: ThemeMode;
  editorSize: number;
  /** A theme of the catalog by its id, or `default`. */
  accent: string;
  /** Whether a dark theme shows PDF pages dimmed, not as printed. */
  dimPages: boolean;
}

const DEFAULT_PREFS: AppearancePrefs = {
  mode: 'dark',
  editorSize: typeScale.editorMono,
  accent: 'default',
  dimPages: true,
};

/** Stored prefs merged over defaults. */
export function loadAppearance(): AppearancePrefs {
  try {
    const stored = JSON.parse(readPref('appearance') ?? '{}') as Partial<AppearancePrefs>;
    return { ...DEFAULT_PREFS, ...stored };
  } catch {
    return DEFAULT_PREFS;
  }
}

/** Persist the whole prefs object under one versioned key. */
export function saveAppearance(prefs: AppearancePrefs): void {
  writePref('appearance', JSON.stringify(prefs));
}
