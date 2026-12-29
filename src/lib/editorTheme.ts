// editorTheme.ts — CodeMirror styling synced to the app theme.
//
// Surface and syntax token colors follow the app theme.
// Token colors take the theme's hues, adjusted until each one reaches WCAG
// AA contrast against the editor background.

import { HighlightStyle, syntaxHighlighting } from '@codemirror/language';
import { EditorView } from '@codemirror/view';
import { tags } from '@lezer/highlight';
import { alpha, darken, getContrastRatio, lighten, type Theme } from '@mui/material/styles';
import { typeScale } from './theme';

/** WCAG AA for normal-size text. */
const MIN_CONTRAST = 4.5;

/** `color`, lightened on a dark background or darkened on a light one until
 *  it reaches MIN_CONTRAST against `background`. */
function readable(color: string, background: string, dark: boolean): string {
  let c = color;
  for (let step = 0; getContrastRatio(c, background) < MIN_CONTRAST && step < 20; step += 1) {
    c = dark ? lighten(c, 0.1) : darken(c, 0.1);
  }
  return c;
}

interface SyntaxColors {
  command: string;
  math: string;
  comment: string;
  brace: string;
}

/** Token colors for the LaTeX grammar (src/lib/texMode.ts): commands in the
 *  theme's primary hue, math in its string hue, comments dimmed. */
function syntaxColors(theme: Theme): SyntaxColors {
  const bg = theme.palette.background.paper;
  const fg = theme.palette.text.primary;
  const dark = theme.palette.mode === 'dark';
  return {
    command: readable(theme.palette.primary.main, bg, dark),
    math: readable(theme.palette.success.main, bg, dark),
    comment: readable(dark ? darken(fg, 0.4) : lighten(fg, 0.4), bg, dark),
    brace: readable(fg, bg, dark),
  };
}

/** The editor's look at `fontSize` px under the app theme, as extensions. */
export function editorTheme(fontSize: number, theme: Theme) {
  const { background, text, divider, primary, action } = theme.palette;
  const c = syntaxColors(theme);
  const view = EditorView.theme({
    '&': {
      backgroundColor: background.paper,
      color: text.primary,
      fontFamily: typeScale.editorFamily,
      fontSize: `${fontSize}px`,
    },
    '.cm-content': { lineHeight: '1.5', fontFeatureSettings: '"liga" 0' },
    '.cm-cursor': { borderLeftColor: text.primary },
    '.cm-selectionBackground': { backgroundColor: alpha(primary.main, 0.25) },
    '.cm-gutters': {
      backgroundColor: background.paper,
      color: c.comment,
      borderRightColor: divider,
    },
    '.cm-activeLineGutter': { backgroundColor: action.selected },
    '.cm-tooltip': {
      backgroundColor: background.paper,
      color: text.primary,
      borderColor: divider,
    },
  });
  const highlight = HighlightStyle.define([
    { tag: tags.keyword, color: c.command },
    { tag: tags.string, color: c.math },
    { tag: tags.comment, color: c.comment, fontStyle: 'italic' },
    { tag: tags.bracket, color: c.brace },
  ]);
  return [view, syntaxHighlighting(highlight)];
}
