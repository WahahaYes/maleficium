// theme.ts — single source for the themes' colors and the type scale.

import { createTheme } from '@mui/material';
import { darken, getContrastRatio, lighten, type Shadows } from '@mui/material/styles';
import type { AppearancePrefs } from './appearance';

export type ThemeMode = 'dark' | 'light';

declare module '@mui/material/styles' {
  interface Theme {
    preview: { pageFilter: string };
  }
  interface ThemeOptions {
    preview?: { pageFilter?: string };
  }
}

/** The colors of a theme. */
interface Colors {
  mode: ThemeMode;
  background: string;
  /** Menus, dialogs and the editor. */
  paper: string;
  text: string;
  red: string;
  yellow: string;
  /** Success, and math in the editor. */
  green: string;
  /** Buttons, links, and commands in the editor. */
  blue: string;
}

const DEFAULTS: Record<ThemeMode, Colors> = {
  dark: {
    mode: 'dark',
    background: '#1a1b26',
    paper: '#24283b',
    text: '#fff',
    red: '#f7768e',
    yellow: '#e0af68',
    green: '#9ece6a',
    blue: '#7aa2f7',
  },
  light: {
    mode: 'light',
    background: '#fafafa',
    paper: '#ffffff',
    text: 'rgba(0, 0, 0, 0.87)',
    red: '#d32f2f',
    yellow: '#ed6c02',
    green: '#2e7d32',
    blue: '#34548a',
  },
};

/** The bundled themes; `id` is what AppearancePrefs.accent stores. */
export const THEMES: (Colors & { id: string; name: string })[] = [
  {
    id: 'catppuccin-latte',
    name: 'Catppuccin Latte',
    mode: 'light',
    background: '#eff1f5',
    paper: '#f4f5f8',
    text: '#4c4f69',
    red: '#d20f39',
    yellow: '#fe640b',
    green: '#40a02b',
    blue: '#1e66f5',
  },
  {
    id: 'catppuccin-mocha',
    name: 'Catppuccin Mocha',
    mode: 'dark',
    background: '#1e1e2e',
    paper: '#393947',
    text: '#cdd6f4',
    red: '#f38ba8',
    yellow: '#fab387',
    green: '#a6e3a1',
    blue: '#89b4fa',
  },
  {
    id: 'github-dark',
    name: 'GitHub Dark',
    mode: 'dark',
    background: '#0d1117',
    paper: '#2a2d32',
    text: '#e6edf3',
    red: '#f85149',
    yellow: '#d29922',
    green: '#3fb950',
    blue: '#2f81f7',
  },
  {
    id: 'github-light',
    name: 'GitHub Light',
    mode: 'light',
    background: '#ffffff',
    paper: '#ffffff',
    text: '#1f2328',
    red: '#cf222e',
    yellow: '#9a6700',
    green: '#1a7f37',
    blue: '#0969da',
  },
  {
    id: 'nord',
    name: 'Nord',
    mode: 'dark',
    background: '#2e3440',
    paper: '#474c56',
    text: '#d8dee9',
    red: '#bf616a',
    yellow: '#ebcb8b',
    green: '#a3be8c',
    blue: '#88c0d0',
  },
  {
    id: 'solarized-light',
    name: 'Solarized Light',
    mode: 'light',
    background: '#fdf6e3',
    paper: '#fdf9ec',
    text: '#657b83',
    red: '#dc322f',
    yellow: '#b58900',
    green: '#2aa198',
    blue: '#268bd2',
  },
];

/** The CSS filter of a dimmed PDF page. */
const DIMMED = 'brightness(0.82) contrast(1.05)';

export const typeScale = {
  editorMono: 14,
  ui: 13,
  caption: 11,
  /** Dense rows: log lines. */
  dense: 12,
  /** Chords, accelerators, and log lines outside the editor. */
  uiMonoFamily: 'monospace',
  editorFamily: "'JetBrains Mono', ui-monospace, SFMono-Regular, Menlo, monospace",
} as const;

/** Flattened elevation: soft border-shadow at rest, hairlines above. */
const flatShadows = Array.from({ length: 25 }, (_, i) =>
  i === 0 ? 'none' : i === 1 ? '0 0 0 1px rgba(0, 0, 0, 0.08)' : '0 0 0 1px rgba(0, 0, 0, 0.06)',
) as Shadows;

/** WCAG AA for normal-size text. */
const MIN_CONTRAST = 4.5;

/** `color`, lightened on a dark background or darkened on a light one until
 *  it reaches MIN_CONTRAST against `background`. */
export function readable(color: string, background: string, dark: boolean): string {
  let c = color;
  for (let step = 0; getContrastRatio(c, background) < MIN_CONTRAST && step < 20; step += 1) {
    c = dark ? lighten(c, 0.1) : darken(c, 0.1);
  }
  return c;
}

/** App theme factory: prefs in, MUI theme out. */
export function createAppTheme(prefs: AppearancePrefs) {
  const c = THEMES.find((t) => t.id === prefs.accent) ?? DEFAULTS[prefs.mode];
  const dark = c.mode === 'dark';
  /** Read as text on both the window, as in the log, and on paper, as in a notice. */
  const text = (color: string) => readable(readable(color, c.background, dark), c.paper, dark);
  return createTheme({
    preview: { pageFilter: dark && prefs.dimPages ? DIMMED : 'none' },
    palette: {
      mode: c.mode,
      primary: { main: c.blue },
      success: { main: text(c.green) },
      warning: { main: text(c.yellow) },
      error: { main: text(c.red) },
      background: { default: c.background, paper: c.paper },
      text: { primary: c.text },
    },
    typography: {
      fontSize: typeScale.ui,
      fontFamily: 'Inter, system-ui, sans-serif',
      fontWeightLight: 400,
      fontWeightRegular: 400,
      fontWeightMedium: 500,
      fontWeightBold: 700,
    },
    shape: { borderRadius: 8 },
    shadows: flatShadows,
    transitions: {
      duration: {
        shortest: 100,
        shorter: 120,
        short: 150,
        standard: 150,
        complex: 200,
        enteringScreen: 150,
        leavingScreen: 120,
      },
    },
    components: {
      MuiButtonBase: { defaultProps: { disableRipple: true } },
      MuiButton: {
        defaultProps: { size: 'small' },
        styleOverrides: { root: { borderRadius: 6 } },
      },
      MuiChip: { defaultProps: { size: 'small' } },
      MuiToolbar: { defaultProps: { variant: 'dense' } },
      MuiPaper: {
        styleOverrides: {
          root: { borderRadius: 12, backgroundImage: 'none' },
        },
      },
    },
  });
}
