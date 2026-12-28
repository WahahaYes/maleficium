// appearance.test.ts — default prefs produce the default theme tokens.

import { describe, expect, it, vi, beforeEach } from 'vitest';
import { DEFAULT_PREFS, loadAppearance, saveAppearance } from './appearance';
import type { AppearancePrefs } from './appearance';
import { createAppTheme, PAGE_FILTERS, pageFilter } from './theme';

const mem: Record<string, string> = {};
vi.stubGlobal('localStorage', {
  getItem: (k: string) => mem[k] ?? null,
  setItem: (k: string, v: string) => {
    mem[k] = v;
  },
  removeItem: (k: string) => {
    delete mem[k];
  },
});

beforeEach(() => {
  for (const k of Object.keys(mem)) delete mem[k];
});

describe('default prefs preserve current visuals', () => {
  it('applies scale overrides and fixes the radius ladder', () => {
    const theme = createAppTheme({ ...DEFAULT_PREFS, uiScale: 2 });
    expect(theme.shape.borderRadius).toBe(8);
    expect(theme.typography.fontSize).toBe(26);
  });
});

describe('appearance persistence', () => {
  it('round-trips prefs through the store', () => {
    const prefs: AppearancePrefs = { ...DEFAULT_PREFS, mode: 'light', accent: 'dracula' };
    saveAppearance(prefs);
    expect(loadAppearance()).toEqual(prefs);
  });

  it('falls back to defaults on missing or corrupt data', () => {
    expect(loadAppearance()).toEqual(DEFAULT_PREFS);
    mem['maleficium.appearance.v1'] = '{broken';
    expect(loadAppearance()).toEqual(DEFAULT_PREFS);
    mem['maleficium.appearance.v1'] = JSON.stringify({ mode: 'neon', uiScale: 99 });
    const loaded = loadAppearance();
    expect(loaded.mode).toBe('dark');
    expect(loaded.uiScale).toBe(99);
  });
});

describe('page dimming', () => {
  it('dims pages by default in the dark theme and never in light', () => {
    expect(DEFAULT_PREFS.pageDim).toBe('dim');
    expect(createAppTheme(DEFAULT_PREFS).preview.pageFilter).toBe(PAGE_FILTERS.dim);
    expect(createAppTheme({ ...DEFAULT_PREFS, mode: 'light' }).preview.pageFilter).toBe('none');
    expect(pageFilter(false, 'invert')).toBe('none');
    expect(pageFilter(true, 'invert')).toBe(PAGE_FILTERS.invert);
    expect(pageFilter(true, 'off')).toBe('none');
  });

  it('round-trips the pref and rejects unknown values', () => {
    saveAppearance({ ...DEFAULT_PREFS, pageDim: 'invert' });
    expect(loadAppearance().pageDim).toBe('invert');
    mem['maleficium.appearance.v1'] = JSON.stringify({ pageDim: 'sepia' });
    expect(loadAppearance().pageDim).toBe('dim');
  });
});
