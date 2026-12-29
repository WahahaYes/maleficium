// article.ts — view logic for the in-app Article tab.
//
// The article renders its bundle bytes in a sandboxed frame of the main
// window. Neither it nor a widget in it can call an app command:
// - The frame has no origin, and Tauri refuses an `ipc:` request without one.
// - On Linux and macOS a frame never holds the invoke key, which Tauri asks of
//   every call.
// - On Windows a frame does hold it, but the messages a frame posts are not
//   delivered to the app.

import { readPref, writePref } from './prefs';

/**
 * Whether the Article tab should load by itself: it is open, the main file
 * has another pdf than the one last tried, and neither a compile of it nor a load
 * runs.
 */
export function shouldLoadArticle(
  open: boolean,
  triedStamp: string | null,
  docStamp: string | null,
  busy: boolean,
): boolean {
  return open && !busy && docStamp != null && docStamp !== triedStamp;
}

/**
 * The article frame's sandbox: what the page's widgets may do in an export
 * (reader.js), as a frame gets nothing its parent lacks. Never
 * allow-same-origin: Tauri takes the article scheme's origin for the app's own.
 */
export const ARTICLE_SANDBOX =
  'allow-scripts allow-popups allow-popups-to-escape-sandbox allow-downloads allow-forms allow-modals allow-pointer-lock';

/** Zoom bounds for the article frame, in percent. */
const ARTICLE_ZOOM_MIN = 50;
const ARTICLE_ZOOM_MAX = 200;
const ARTICLE_ZOOM_STEP = 25;

/** Clamp a zoom percent into the article range. */
function clampArticleZoom(percent: number): number {
  if (!Number.isFinite(percent)) return 100;
  return Math.min(ARTICLE_ZOOM_MAX, Math.max(ARTICLE_ZOOM_MIN, Math.round(percent)));
}

/** Step the zoom up or down one notch, clamped. */
export function stepArticleZoom(percent: number, dir: 'in' | 'out'): number {
  return clampArticleZoom(percent + (dir === 'in' ? ARTICLE_ZOOM_STEP : -ARTICLE_ZOOM_STEP));
}

/** The zoom label the toolbar shows. */
export function articleZoomLabel(percent: number): string {
  return `${clampArticleZoom(percent)}%`;
}

/** The Article tab's colour mode: the app's own (system), light or dark. */
export type ArticleMode = 'system' | 'light' | 'dark';

/** The light or dark the article shows: `system` follows the app's theme. */
export function resolveArticleMode(choice: ArticleMode, appDark: boolean): 'light' | 'dark' {
  if (choice === 'system') return appDark ? 'dark' : 'light';
  return choice;
}

/** The message that sets the frame's mode (its own toggle then hides). */
export function articleModeMessage(mode: 'light' | 'dark'): {
  mfw: 1;
  type: 'article-mode';
  mode: 'light' | 'dark';
} {
  return { mfw: 1, type: 'article-mode', mode };
}

/** The remembered choice on this device (system when none). */
export function loadArticleMode(): ArticleMode {
  const v = readPref('articleMode');
  return v === 'light' || v === 'dark' ? v : 'system';
}

/** Remember the choice on this device. */
export function saveArticleMode(mode: ArticleMode): void {
  writePref('articleMode', mode);
}
