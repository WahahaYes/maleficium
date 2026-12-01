// m-kit `legend`: a key for categorical colours, and a colour bar for a
// continuous scale. Colours are CSS values (typically `scales` output), so a
// legend repaints with the theme on its own.
import { formatNumber } from './scales';
import { h, injectStyle } from '../kit-internal/dom';

const CSS = `
.mkit-legend { display: flex; flex-wrap: wrap; gap: var(--m-space-1, 4px) var(--m-space-3, 12px); margin: 0; padding: 0; list-style: none;
  font: var(--m-size-small, 13px) / var(--m-leading, 1.4) var(--m-font-body, system-ui, sans-serif); color: var(--m-figure-ink); }
.mkit-legend.mkit-vertical { flex-direction: column; }
.mkit-legend-title { font-weight: 600; }
.mkit-legend button { all: unset; display: inline-flex; align-items: center; gap: var(--m-space-2, 8px); cursor: default; border-radius: 3px; }
.mkit-legend.mkit-toggleable button { cursor: pointer; }
.mkit-legend button:focus-visible { outline: 2px solid var(--m-figure-accent); outline-offset: 2px; }
.mkit-swatch { width: 12px; height: 12px; border-radius: 3px; flex: none; }
.mkit-legend li.mkit-off { opacity: .4; }
.mkit-legend li.mkit-off .mkit-label { text-decoration: line-through; }
.mkit-colorbar { display: inline-flex; flex-direction: column; gap: 2px; min-width: 8rem; max-width: 100%;
  font: var(--m-size-small, 13px) / var(--m-leading, 1.4) var(--m-font-body, system-ui, sans-serif); color: var(--m-figure-ink); }
.mkit-colorbar .mkit-ramp { height: 10px; border-radius: 3px; border: 1px solid color-mix(in srgb, var(--m-figure-ink) 20%, var(--m-figure-bg)); }
.mkit-colorbar .mkit-ends { display: flex; justify-content: space-between; font-variant-numeric: tabular-nums; }
`;

export interface LegendItem {
  /** Identifies the item in `hidden` and `onToggle`; defaults to the label. */
  key?: string;
  label: string;
  /** A CSS colour, e.g. `var(--m-cat-1)`. */
  color: string;
}

export interface LegendOptions {
  items: LegendItem[];
  title?: string;
  vertical?: boolean;
  /** When set, items are buttons that hide and show; called with the keys now hidden. */
  onToggle?: (hidden: string[]) => void;
}

export interface Legend {
  el: HTMLElement;
  /** The keys of items currently hidden. */
  hidden(): string[];
  /** Replaces the hidden set without calling `onToggle`. */
  setHidden(keys: string[]): void;
}

/** The new hidden keys after clicking `key`: removed if present, added otherwise. */
export function toggleKey(hidden: string[], key: string): string[] {
  return hidden.includes(key) ? hidden.filter((k) => k !== key) : [...hidden, key];
}

/** A legend of coloured swatches and labels, optionally clickable to hide series. */
export function legend(o: LegendOptions): Legend {
  injectStyle('mkit-legend', CSS);
  let hidden: string[] = [];
  const rows = o.items.map((it) => {
    const key = it.key ?? it.label;
    const swatch = h('span', { class: 'mkit-swatch', 'aria-hidden': 'true' });
    swatch.style.background = it.color;
    const btn = h(
      'button',
      {
        type: 'button',
        'aria-pressed': o.onToggle ? 'true' : null,
        disabled: o.onToggle ? null : true,
      },
      swatch,
      h('span', { class: 'mkit-label' }, it.label),
    );
    const li = h('li', {}, btn);
    if (o.onToggle) {
      btn.addEventListener('click', () => {
        hidden = toggleKey(hidden, key);
        paint();
        o.onToggle?.(hidden);
      });
    }
    return { key, li, btn };
  });
  const paint = () => {
    for (const r of rows) {
      const off = hidden.includes(r.key);
      r.li.classList.toggle('mkit-off', off);
      if (o.onToggle) r.btn.setAttribute('aria-pressed', String(!off));
    }
  };
  const list = h(
    'ul',
    {
      class: ['mkit-legend', o.vertical ? 'mkit-vertical' : '', o.onToggle ? 'mkit-toggleable' : '']
        .filter(Boolean)
        .join(' '),
    },
    ...rows.map((r) => r.li),
  );
  const el = o.title ? h('div', {}, h('div', { class: 'mkit-legend-title' }, o.title), list) : list;
  return {
    el,
    hidden: () => [...hidden],
    setHidden: (keys) => {
      hidden = [...keys];
      paint();
    },
  };
}

export interface ColorbarOptions {
  domain: [number, number];
  /** Maps a value in the domain to a CSS colour (e.g. `sequential(domain)`). */
  color: (v: number) => string;
  title?: string;
  format?: (v: number) => string;
}

/** A horizontal ramp of `color` across `domain`, with the end values written below. */
export function colorbar(o: ColorbarOptions): HTMLElement {
  injectStyle('mkit-legend', CSS);
  const fmt = o.format ?? formatNumber;
  const stops = 9;
  const parts: string[] = [];
  for (let i = 0; i < stops; i++) {
    const v = o.domain[0] + ((o.domain[1] - o.domain[0]) * i) / (stops - 1);
    parts.push(`${o.color(v)} ${Math.round((i / (stops - 1)) * 100)}%`);
  }
  const ramp = h('div', {
    class: 'mkit-ramp',
    role: 'img',
    'aria-label': `${fmt(o.domain[0])} to ${fmt(o.domain[1])}`,
  });
  ramp.style.background = `linear-gradient(to right, ${parts.join(', ')})`;
  return h(
    'div',
    { class: 'mkit-colorbar' },
    o.title ? h('div', { class: 'mkit-legend-title' }, o.title) : null,
    ramp,
    h(
      'div',
      { class: 'mkit-ends' },
      h('span', {}, fmt(o.domain[0])),
      h('span', {}, fmt(o.domain[1])),
    ),
  );
}
