// m-kit `layout`: the plate a widget sits on, simple flow containers, plot
// margins, and a width observer. Width comes from the host; height follows
// the content.
import { h, injectStyle } from '../kit-internal/dom';

const CSS = `
.mkit-plate { background: var(--m-figure-bg); color: var(--m-figure-ink); box-sizing: border-box;
  font: var(--m-size-small, 13px) / var(--m-leading, 1.4) var(--m-font-body, system-ui, sans-serif); }
.mkit-stack { display: flex; flex-direction: column; gap: var(--m-space-3, 12px); min-width: 0; }
.mkit-row { display: flex; flex-wrap: wrap; align-items: center; gap: var(--m-space-2, 8px) var(--m-space-3, 12px); min-width: 0; }
.mkit-grid { display: grid; gap: var(--m-space-3, 12px); grid-template-columns: repeat(auto-fit, minmax(var(--mkit-min, 12rem), 1fr)); }
.mkit-panel { background: var(--m-figure-surface); border-radius: var(--m-radius, 4px); padding: var(--m-space-3, 12px); min-width: 0;
  border: 1px solid color-mix(in srgb, var(--m-figure-ink) 14%, var(--m-figure-bg)); }
.mkit-panel > h3 { margin: 0 0 var(--m-space-2, 8px); font: 600 1em var(--m-font-heading, system-ui, sans-serif); }
.mkit-split { display: flex; flex-direction: column; gap: var(--m-space-3, 12px); }
@media (min-width: 560px) { .mkit-split { flex-direction: row; align-items: flex-start; } .mkit-split > :first-child { flex: 1 1 0; min-width: 0; } .mkit-split > :last-child { flex: 0 0 var(--mkit-side, 14rem); } }
`;

type Child = Node | string | null | undefined | false;

/**
 * Paints the document on the figure plate: the plate's background, ink and
 * font, zero margin, and (`inset`, the default) the plate's padding. Call
 * once on load; `parent` is the element to fill (default `document.body`).
 * A widget whose content runs to the frame's edges passes `inset: false`.
 */
export function plate(
  parent: HTMLElement = document.body,
  { inset = true }: { inset?: boolean } = {},
): void {
  injectStyle('mkit-layout', CSS);
  parent.classList.add('mkit-plate');
  parent.style.margin = '0';
  document.documentElement.style.background = 'var(--m-figure-bg)';
  if (inset) parent.style.padding = 'var(--m-space-3, 12px)';
}

/** Children in a column. */
export function stack(...children: Child[]): HTMLElement {
  injectStyle('mkit-layout', CSS);
  return h('div', { class: 'mkit-stack' }, ...children);
}

/** Children in a row that wraps instead of clipping. */
export function row(...children: Child[]): HTMLElement {
  injectStyle('mkit-layout', CSS);
  return h('div', { class: 'mkit-row' }, ...children);
}

/** Children in equal columns that collapse to one on a narrow frame; `minWidth` is a CSS length (default 12rem). */
export function grid(children: Child[], minWidth?: string): HTMLElement {
  injectStyle('mkit-layout', CSS);
  const el = h('div', { class: 'mkit-grid' }, ...children);
  if (minWidth) el.style.setProperty('--mkit-min', minWidth);
  return el;
}

/** A raised box with an optional heading. */
export function panel(title: string | null, ...children: Child[]): HTMLElement {
  injectStyle('mkit-layout', CSS);
  return h('section', { class: 'mkit-panel' }, title ? h('h3', {}, title) : null, ...children);
}

/** `main` beside `side` (a control column, `sideWidth` a CSS length, default 14rem) above 560px, stacked below it. */
export function split(main: Child, side: Child, sideWidth?: string): HTMLElement {
  injectStyle('mkit-layout', CSS);
  const el = h('div', { class: 'mkit-split' }, main, side);
  if (sideWidth) el.style.setProperty('--mkit-side', sideWidth);
  return el;
}

export interface Margin {
  top: number;
  right: number;
  bottom: number;
  left: number;
}

export interface PlotArea extends Margin {
  /** The whole SVG size. */
  width: number;
  height: number;
  /** The inner plotting rectangle's size. */
  innerWidth: number;
  innerHeight: number;
}

/** The plotting rectangle left in a `width` by `height` figure after the margins (default 16, 16, 48, 52), never below 1 px. */
export function plotArea(width: number, height: number, margin: Partial<Margin> = {}): PlotArea {
  const m = { top: 16, right: 16, bottom: 48, left: 52, ...margin };
  return {
    ...m,
    width,
    height,
    innerWidth: Math.max(1, width - m.left - m.right),
    innerHeight: Math.max(1, height - m.top - m.bottom),
  };
}

/** A height for a width at `ratio` (width / height), held between `min` and `max` pixels. */
export function heightFor(width: number, ratio = 1.6, min = 160, max = 480): number {
  return Math.round(Math.min(max, Math.max(min, width / ratio)));
}

/**
 * Calls `cb(width)` now and whenever `el`'s width changes (not its height,
 * which a widget's own content changes). Returns a function that stops.
 */
export function onWidth(el: Element, cb: (width: number) => void): () => void {
  let last = -1;
  const fire = (w: number) => {
    const r = Math.round(w);
    if (r === last || r <= 0) return;
    last = r;
    cb(r);
  };
  const ro = new ResizeObserver((entries) => {
    for (const e of entries) fire(e.contentRect.width);
  });
  ro.observe(el);
  fire(el.getBoundingClientRect().width);
  return () => ro.disconnect();
}
