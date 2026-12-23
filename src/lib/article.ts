// article.ts — view logic for the in-app Article tab.
//
// The article renders its bundle bytes in a sandboxed frame of the main
// window. Neither it nor a widget in it can call an app command:
// - The frame has no origin, and Tauri refuses an `ipc:` request without one.
// - On Linux and macOS a frame never holds the invoke key, which Tauri asks of
//   every call.
// - On Windows a frame does hold it, but the messages a frame posts are not
//   delivered to the app.
//
// Editor-to-article sync is forward-only: the caret's section maps to an
// anchor (below) and the frame scrolls there. There is no inverse sync:
// the article never reports back (no tex-line granularity either). The
// frame only reports where each figure settled, which the app logs; every
// other frame message is dropped.

import type { ArticleWidgetState } from './generated/events';

/** One editor section that can own the caret, with its buffer line. */
export interface SectionLine {
  line: number;
  title: string;
}

/** Collapse whitespace so latexml numbers compare against plain titles. */
function flatTitle(s: string): string {
  return s.split(/\s+/).join(' ').trim();
}

/**
 * Whether an anchor's heading names an editor section: exact, or the
 * anchor's latexml number prefix plus the title ("1 First" owns "First").
 */
export function anchorMatchesSection(anchorText: string, title: string): boolean {
  const a = flatTitle(anchorText);
  const t = flatTitle(title);
  if (!a || !t) return false;
  return a === t || a.endsWith(' ' + t);
}

/**
 * The anchor the caret's line belongs to: the last section at or above the
 * line, walked back until one names an anchor (a deeper subsection the
 * article flattened away falls back to its parent). Occurrence-aware: the
 * Nth same-titled section takes the Nth same-titled anchor. Null when
 * nothing matches (no anchors, no sections, or titles the article lacks).
 */
export function anchorForLine(
  line: number,
  sections: readonly SectionLine[],
  anchors: readonly { id: string; text: string }[],
): string | null {
  if (!anchors.length || !sections.length) return null;
  let at = -1;
  for (let k = 0; k < sections.length; k++) {
    if (sections[k].line <= line) at = k;
    else break;
  }
  if (at < 0) at = 0;
  for (let j = at; j >= 0; j--) {
    const title = flatTitle(sections[j].title);
    if (!title) continue;
    let occ = 0;
    for (let k = 0; k <= j; k++) {
      if (flatTitle(sections[k].title) === title) occ++;
    }
    let seen = 0;
    for (const a of anchors) {
      if (!anchorMatchesSection(a.text, title)) continue;
      seen++;
      if (seen === occ) return a.id;
    }
  }
  return null;
}

/** The parent-to-frame scroll the bytes answer (reader.js scrolls + flashes). */
export function articleScrollMessage(id: string): { mfw: 1; type: 'article-scroll'; id: string } {
  return { mfw: 1, type: 'article-scroll', id };
}

/**
 * Whether a new compile stamp should reload the article: a page shown, a
 * newer output stamp, no compile running, and something to load from.
 * Never loads on its own: with no page shown the first visit stays manual.
 */
export function shouldRefreshArticle(
  shown: string | null,
  loadedStamp: number,
  docStamp: number | null,
  compiling: boolean,
  canLoad: boolean,
): boolean {
  return (
    shown != null &&
    shown !== '' &&
    canLoad &&
    !compiling &&
    docStamp != null &&
    docStamp > loadedStamp
  );
}

/**
 * The article frame's sandbox: what the page's widgets may do in an export
 * (reader.js), as a frame gets nothing its parent lacks. Never
 * allow-same-origin: Tauri takes the article scheme's origin for the app's own.
 */
export const ARTICLE_SANDBOX =
  'allow-scripts allow-popups allow-popups-to-escape-sandbox allow-downloads allow-forms allow-modals allow-pointer-lock';

const WIDGET_STATES: readonly ArticleWidgetState[] = ['ready', 'poster-only'];

/**
 * A figure state the article frame reports, `{ mfw: 1, type:
 * 'article-widget', widgetId, state }`, from the frame itself (it is
 * opaque-origin, so its messages arrive with origin "null"); null for
 * anything else. The app only logs it.
 */
export function articleWidgetState(
  data: unknown,
  origin: string,
  source: unknown,
  frame: unknown,
): { widgetId: string; state: ArticleWidgetState } | null {
  if (source == null || source !== frame || origin !== 'null') return null;
  if (typeof data !== 'object' || data === null) return null;
  const d = data as Record<string, unknown>;
  const id = d['widgetId'];
  const state = d['state'];
  if (d['mfw'] !== 1 || d['type'] !== 'article-widget') return null;
  if (typeof id !== 'string' || id.length === 0 || id.length > 63) return null;
  if (!WIDGET_STATES.includes(state as ArticleWidgetState)) return null;
  return { widgetId: id, state: state as ArticleWidgetState };
}

/**
 * Whether the Article tab can show anything: bytes loaded, and no compile
 * running (the bundle would describe the previous document).
 */
export function articleAvailable(html: string | null, compiling: boolean): boolean {
  return html != null && html !== '' && !compiling;
}

/** Zoom bounds for the article frame, in percent. */
export const ARTICLE_ZOOM_MIN = 50;
export const ARTICLE_ZOOM_MAX = 200;
const ARTICLE_ZOOM_STEP = 25;

/** Clamp a zoom percent into the article range. */
export function clampArticleZoom(percent: number): number {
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

const ARTICLE_MODE_KEY = 'maleficium.articleMode';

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

/** The remembered choice on this device (system when none or unreadable). */
export function loadArticleMode(): ArticleMode {
  try {
    const v = window.localStorage.getItem(ARTICLE_MODE_KEY);
    return v === 'light' || v === 'dark' || v === 'system' ? v : 'system';
  } catch {
    return 'system';
  }
}

/** Remember the choice on this device (best effort). */
export function saveArticleMode(mode: ArticleMode): void {
  try {
    window.localStorage.setItem(ARTICLE_MODE_KEY, mode);
  } catch {
    // Not kept; the choice holds for this run.
  }
}
