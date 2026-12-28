// prefs.ts — small settings kept on this device, as text in localStorage.
//
// Without storage (private mode) a read gives null and a write does nothing.

/** Where each setting is stored. */
const KEYS = {
  appearance: 'maleficium.appearance.v1',
  layout: 'maleficium.layout',
  previewZoom: 'maleficium.previewZoom.v1',
  articleMode: 'maleficium.articleMode',
  autoCompile: 'maleficium.autoCompile.v1',
  precheckPopup: 'maleficium.precheckPopup.v1',
  recentProjects: 'maleficium.recentProjects.v1',
} as const;

type Pref = keyof typeof KEYS;

export function readPref(pref: Pref): string | null {
  try {
    return localStorage.getItem(KEYS[pref]);
  } catch {
    return null;
  }
}

export function writePref(pref: Pref, value: string): void {
  try {
    localStorage.setItem(KEYS[pref], value);
  } catch {
    // The setting lasts for this run only.
  }
}

/** Whether a switch that starts on is on. */
export function loadSwitch(pref: Pref): boolean {
  return readPref(pref) !== 'false';
}

export function saveSwitch(pref: Pref, on: boolean): void {
  writePref(pref, String(on));
}
