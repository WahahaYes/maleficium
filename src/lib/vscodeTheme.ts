// vscodeTheme.ts — app palette hues read from VSCode theme sources.
//
// Accepts the JSONC dialects shipped upstream (comments, trailing
// commas). Missing hues fall back to built-ins; the background's luminance
// tells dark from light.

import { getLuminance } from '@mui/material/styles';

interface Tier1 {
  background: string;
  foreground: string;
  red: string;
  green: string;
  blue: string;
  yellow: string;
  isDark: boolean;
}

interface TokenColor {
  scope?: string | string[];
  settings?: { foreground?: string };
}

interface ThemeDoc {
  colors?: Record<string, string>;
  tokenColors?: TokenColor[];
}

const FALLBACK = {
  background: '#1a1b26',
  foreground: '#a9b1d1',
  red: '#f7768e',
  green: '#9ece6a',
  blue: '#7aa2f7',
  yellow: '#e0af68',
};

/** Parse a theme source: JSON with comments and trailing commas outside strings. */
function parse(text: string): ThemeDoc {
  const bare = text.replace(
    /("(?:\\.|[^"\\])*")|\/\/.*|\/\*[\s\S]*?\*\//g,
    (_, string?: string) => string ?? '',
  );
  return JSON.parse(bare.replace(/,(\s*[}\]])/g, '$1')) as ThemeDoc;
}

/** First token foreground whose scope list names a string scope. */
function stringHue(tokens: TokenColor[] | undefined): string | undefined {
  for (const t of tokens ?? []) {
    const scopes = Array.isArray(t.scope) ? t.scope : String(t.scope ?? '').split(',');
    if (scopes.map((s) => s.trim()).some((s) => s === 'string' || s.startsWith('string.'))) {
      if (t.settings?.foreground) return t.settings.foreground;
    }
  }
  return undefined;
}

/** The hues of a theme source, with built-in fallbacks. */
export function resolveTier1(source: string): Tier1 {
  const { colors: c = {}, tokenColors } = parse(source);
  const background = c['editor.background'] ?? FALLBACK.background;
  return {
    background,
    foreground: c['editor.foreground'] ?? FALLBACK.foreground,
    red: c['editorError.foreground'] ?? FALLBACK.red,
    green: stringHue(tokenColors) ?? FALLBACK.green,
    blue: c['textLink.foreground'] ?? c['editorInfo.foreground'] ?? FALLBACK.blue,
    yellow: c['editorWarning.foreground'] ?? FALLBACK.yellow,
    isDark: getLuminance(background) < 0.3,
  };
}
