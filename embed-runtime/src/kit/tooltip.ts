// m-kit `tooltip`: a hover and focus tooltip in the theme's tooltip tokens.
// One element per tooltip, filled with text nodes only (the values are the
// widget's data), placed beside the pointer and kept on screen.
import { h, injectStyle } from '../kit-internal/dom';

const CSS = `
.mkit-tooltip { position: fixed; z-index: 10; left: 0; top: 0; max-width: min(20rem, 90vw); box-sizing: border-box; pointer-events: none;
  padding: var(--m-space-1, 4px) var(--m-space-2, 8px); border-radius: var(--m-radius, 4px);
  background: var(--m-tooltip-bg); color: var(--m-tooltip-fg); border: 1px solid var(--m-tooltip-border); box-shadow: var(--m-shadow);
  font: var(--m-size-small, 13px) / var(--m-leading, 1.4) var(--m-font-body, system-ui, sans-serif); }
.mkit-tooltip[hidden] { display: none; }
.mkit-tooltip .mkit-tip-title { font-weight: 600; }
.mkit-tooltip .mkit-tip-row { display: flex; justify-content: space-between; gap: var(--m-space-3, 12px); }
.mkit-tooltip .mkit-tip-key { opacity: .7; }
.mkit-tooltip .mkit-tip-value { font-variant-numeric: tabular-nums; }
`;

/** The most rows shown, and the longest key and value, in characters. */
export const MAX_ROWS = 12;
export const MAX_KEY = 40;
export const MAX_VALUE = 120;

/** What a tooltip shows: an optional title and key/value rows. */
export interface TipContent {
  title?: string;
  rows?: [string, string][];
}

/** `s` cut to `n` characters with an ellipsis. */
export function clip(s: string, n: number): string {
  return s.length > n ? `${s.slice(0, n - 1)}…` : s;
}

/**
 * Content from a plain object: a `title` field becomes the title, other
 * string, number and boolean fields become rows (at most MAX_ROWS, long text
 * cut). Null when nothing would show.
 */
export function contentOf(data: Record<string, unknown>): TipContent | null {
  let title: string | undefined;
  const rows: [string, string][] = [];
  for (const [k, v] of Object.entries(data)) {
    const text =
      typeof v === 'string' || typeof v === 'boolean'
        ? String(v)
        : typeof v === 'number' && Number.isFinite(v)
          ? String(v)
          : null;
    if (text === null) continue;
    if (k === 'title' && title === undefined) title = clip(text, MAX_VALUE);
    else if (rows.length < MAX_ROWS) rows.push([clip(k, MAX_KEY), clip(text, MAX_VALUE)]);
  }
  return title === undefined && rows.length === 0 ? null : { title, rows };
}

/**
 * Where a `w` by `h` tooltip goes for a pointer at (`x`, `y`) in a `vw` by
 * `vh` viewport: below right of the pointer, flipped to the other side where
 * it would run off, and held `margin` inside the viewport.
 */
export function place(
  x: number,
  y: number,
  w: number,
  hgt: number,
  vw: number,
  vh: number,
  gap = 12,
  margin = 4,
): { left: number; top: number } {
  let left = x + gap;
  let top = y + gap;
  if (left + w > vw - margin) left = x - gap - w;
  if (top + hgt > vh - margin) top = y - gap - hgt;
  const clamp = (v: number, size: number, max: number) =>
    Math.max(margin, Math.min(v, max - margin - size));
  return { left: clamp(left, w, vw), top: clamp(top, hgt, vh) };
}

export interface Tooltip {
  el: HTMLElement;
  /** Shows `content` near viewport point (`x`, `y`); null content hides. */
  show(content: TipContent | null, x: number, y: number): void;
  hide(): void;
  /**
   * Shows `resolve(event)` while the pointer moves over `target`, and from
   * its focus (at the target's corner); hides on leave and blur. Returns a
   * function that detaches.
   */
  attach(target: Element, resolve: (e: Event) => TipContent | null): () => void;
}

/** A tooltip appended to `parent` (default `document.body`). */
export function tooltip(parent: Element = document.body): Tooltip {
  injectStyle('mkit-tooltip', CSS);
  const el = h('div', { class: 'mkit-tooltip', role: 'tooltip', hidden: true });
  parent.append(el);
  const hide = () => {
    el.hidden = true;
    el.textContent = '';
  };
  const show = (c: TipContent | null, x: number, y: number) => {
    if (!c || (c.title === undefined && !(c.rows && c.rows.length))) return hide();
    el.textContent = '';
    if (c.title !== undefined) el.append(h('div', { class: 'mkit-tip-title' }, c.title));
    for (const [k, v] of c.rows ?? []) {
      el.append(
        h(
          'div',
          { class: 'mkit-tip-row' },
          h('span', { class: 'mkit-tip-key' }, k),
          h('span', { class: 'mkit-tip-value' }, v),
        ),
      );
    }
    el.hidden = false;
    const r = el.getBoundingClientRect();
    const p = place(x, y, r.width, r.height, window.innerWidth, window.innerHeight);
    el.style.left = `${p.left}px`;
    el.style.top = `${p.top}px`;
  };
  const attach = (target: Element, resolve: (e: Event) => TipContent | null) => {
    const move = (e: Event) => {
      const m = e as MouseEvent;
      show(resolve(e), m.clientX, m.clientY);
    };
    const focus = (e: Event) => {
      const r = target.getBoundingClientRect();
      show(resolve(e), r.left + r.width / 2, r.top + r.height / 2);
    };
    target.addEventListener('pointermove', move);
    target.addEventListener('pointerleave', hide);
    target.addEventListener('focus', focus);
    target.addEventListener('blur', hide);
    return () => {
      target.removeEventListener('pointermove', move);
      target.removeEventListener('pointerleave', hide);
      target.removeEventListener('focus', focus);
      target.removeEventListener('blur', hide);
      hide();
    };
  };
  return { el, show, hide, attach };
}
