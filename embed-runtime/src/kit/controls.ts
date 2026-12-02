// m-kit `controls`: labelled form controls on the figure plate. Each is a
// native element (keyboard and touch work as the browser gives them) wrapped
// in a label, styled from the theme tokens.
import { h, injectStyle } from '../kit-internal/dom';

const CSS = `
.mkit-control { display: flex; flex-direction: column; gap: var(--m-space-1, 4px); min-width: 0;
  font: var(--m-size-small, 13px) / var(--m-leading, 1.4) var(--m-font-body, system-ui, sans-serif); color: var(--m-figure-ink); }
.mkit-control > .mkit-head { display: flex; justify-content: space-between; gap: var(--m-space-2, 8px); }
.mkit-control .mkit-value { font-variant-numeric: tabular-nums; color: color-mix(in srgb, var(--m-figure-ink) 72%, var(--m-figure-bg)); }
.mkit-control input[type=range] { width: 100%; margin: 0; accent-color: var(--m-figure-accent); min-height: 24px; }
.mkit-control.mkit-inline { flex-direction: row; align-items: center; }
.mkit-control select, .mkit-button { font: inherit; color: inherit; min-height: 32px; padding: 2px var(--m-space-2, 8px);
  background: var(--m-figure-surface); border: 1px solid color-mix(in srgb, var(--m-figure-ink) 25%, var(--m-figure-bg));
  border-radius: var(--m-radius, 4px); }
.mkit-button { cursor: pointer; }
.mkit-button:hover { border-color: var(--m-figure-accent); }
.mkit-button:active { background: color-mix(in srgb, var(--m-figure-accent) 16%, var(--m-figure-surface)); }
.mkit-button.mkit-primary { background: var(--m-figure-accent); border-color: var(--m-figure-accent); color: var(--m-figure-bg); }
.mkit-toggle { position: relative; display: inline-flex; flex: none; width: 36px; height: 20px; }
.mkit-toggle input { position: absolute; inset: 0; margin: 0; opacity: 0; cursor: pointer; }
.mkit-toggle .mkit-track { width: 100%; height: 100%; border-radius: 10px; box-sizing: border-box; pointer-events: none;
  background: var(--m-figure-surface); border: 1px solid color-mix(in srgb, var(--m-figure-ink) 30%, var(--m-figure-bg)); transition: background .12s; }
.mkit-toggle .mkit-track::after { content: ''; position: absolute; top: 3px; left: 3px; width: 12px; height: 12px; border-radius: 50%;
  background: color-mix(in srgb, var(--m-figure-ink) 60%, var(--m-figure-bg)); transition: transform .12s, background .12s; }
.mkit-toggle input:checked + .mkit-track { background: var(--m-figure-accent); border-color: var(--m-figure-accent); }
.mkit-toggle input:checked + .mkit-track::after { transform: translateX(16px); background: var(--m-figure-bg); }
.mkit-control :focus-visible, .mkit-button:focus-visible, .mkit-toggle input:focus-visible + .mkit-track { outline: 2px solid var(--m-figure-accent); outline-offset: 2px; }
.mkit-brush { position: absolute; cursor: crosshair; touch-action: none; }
.mkit-brush:focus-visible { outline: 2px solid var(--m-figure-accent); outline-offset: 2px; }
.mkit-brush-band { position: absolute; top: 0; bottom: 0; pointer-events: none;
  background: color-mix(in srgb, var(--m-figure-accent) 18%, transparent);
  border-left: 1px solid var(--m-figure-accent); border-right: 1px solid var(--m-figure-accent); }
@media (pointer: coarse) { .mkit-control input[type=range], .mkit-control select, .mkit-button { min-height: 44px; } .mkit-toggle { width: 48px; height: 28px; } }
`;

/** What every control returns: its root element and a way to read or set its value. */
export interface Control<T> {
  el: HTMLElement;
  value(): T;
  /** Sets the value without calling the change handler. */
  set(value: T): void;
}

/** `value` held to [min, max] and snapped to the nearest `step` from `min`; NaN gives `min`. */
export function snap(value: number, min: number, max: number, step?: number): number {
  if (Number.isNaN(value)) return min;
  let v = Math.min(max, Math.max(min, value));
  if (step && step > 0) {
    v = min + Math.round((v - min) / step) * step;
    v = Math.min(max, v);
    const decimals = (String(step).split('.')[1] ?? '').length;
    v = Number(v.toFixed(decimals));
  }
  return v;
}

export interface SliderOptions {
  label: string;
  min: number;
  max: number;
  step?: number;
  value?: number;
  /** Text shown for the current value (default: the number). */
  format?: (v: number) => string;
  /** Called with the value as the thumb moves. */
  onInput?: (v: number) => void;
}

/** A labelled range slider with a live value readout. */
export function slider(o: SliderOptions): Control<number> {
  injectStyle('mkit-controls', CSS);
  const fmt = o.format ?? String;
  const input = h('input', {
    type: 'range',
    min: o.min,
    max: o.max,
    step: o.step ?? 'any',
  });
  const readout = h('span', { class: 'mkit-value' });
  const set = (v: number) => {
    const c = snap(v, o.min, o.max, o.step);
    input.value = String(c);
    readout.textContent = fmt(c);
  };
  set(o.value ?? o.min);
  input.addEventListener('input', () => {
    const c = snap(Number(input.value), o.min, o.max, o.step);
    readout.textContent = fmt(c);
    o.onInput?.(c);
  });
  const el = h(
    'label',
    { class: 'mkit-control' },
    h('span', { class: 'mkit-head' }, h('span', {}, o.label), readout),
    input,
  );
  return { el, value: () => snap(Number(input.value), o.min, o.max, o.step), set };
}

export interface ToggleOptions {
  label: string;
  value?: boolean;
  onChange?: (v: boolean) => void;
}

/** A labelled on/off switch (a checkbox with `role="switch"`). */
export function toggle(o: ToggleOptions): Control<boolean> {
  injectStyle('mkit-controls', CSS);
  const input = h('input', { type: 'checkbox', role: 'switch' });
  input.checked = o.value ?? false;
  input.addEventListener('change', () => o.onChange?.(input.checked));
  const el = h(
    'label',
    { class: 'mkit-control mkit-inline' },
    h('span', { class: 'mkit-toggle' }, input, h('span', { class: 'mkit-track' })),
    h('span', {}, o.label),
  );
  return {
    el,
    value: () => input.checked,
    set: (v) => {
      input.checked = v;
    },
  };
}

export interface SelectOptions {
  label: string;
  /** Plain strings, or `{value, label}` pairs. */
  options: (string | { value: string; label: string })[];
  value?: string;
  onChange?: (v: string) => void;
}

/** A labelled drop-down. An initial value that is not an option selects the first. */
export function select(o: SelectOptions): Control<string> {
  injectStyle('mkit-controls', CSS);
  const opts = o.options.map((x) => (typeof x === 'string' ? { value: x, label: x } : x));
  const input = h('select', {}, ...opts.map((x) => h('option', { value: x.value }, x.label)));
  const set = (v: string) => {
    input.value = opts.some((x) => x.value === v) ? v : (opts[0]?.value ?? '');
  };
  set(o.value ?? '');
  input.addEventListener('change', () => o.onChange?.(input.value));
  const el = h('label', { class: 'mkit-control' }, h('span', {}, o.label), input);
  return { el, value: () => input.value, set };
}

export interface ButtonOptions {
  label: string;
  onClick?: () => void;
  /** Filled with the accent colour. */
  primary?: boolean;
}

/** A push button; the returned element is the `<button>`. */
export function button(o: ButtonOptions): HTMLButtonElement {
  injectStyle('mkit-controls', CSS);
  const b = h(
    'button',
    { type: 'button', class: o.primary ? 'mkit-button mkit-primary' : 'mkit-button' },
    o.label,
  );
  b.addEventListener('click', () => o.onClick?.());
  return b;
}

/** The part of a scale a brush needs: data to position and back. */
export interface BrushScale {
  (value: number): number;
  invert(position: number): number;
}

export interface BrushOptions {
  /** The element drawn on: a canvas, an SVG or any box. Its parent holds the brush. */
  target: HTMLElement | SVGElement;
  /**
   * The x scale, from data values to the target's own coordinates, or a
   * function returning the current one for a plot that rebuilds its scale
   * as it resizes (call `set(value())` after redrawing).
   */
  scale: BrushScale | (() => BrushScale | null);
  /** The target's width in the scale's coordinates (a canvas's `width`, an SVG's viewBox width); default its CSS width. */
  width?: number;
  /** Called as the brush is dragged with `[low, high]` in data values, and with null when it is cleared. */
  onBrush?: (range: [number, number] | null) => void;
  /** What the brush selects, for assistive technology (default `Brush`). */
  label?: string;
}

/** A horizontal brush: `value()` is the range in data values, or null. */
export type Brush = Control<[number, number] | null>;

/**
 * The data range between two pointer positions in CSS pixels across a
 * target `cssWidth` wide whose scale works in `width` units, low first.
 */
export function brushRange(
  a: number,
  b: number,
  cssWidth: number,
  width: number,
  scale: BrushScale,
): [number, number] {
  const k = cssWidth > 0 ? width / cssWidth : 1;
  const u = scale.invert(a * k);
  const v = scale.invert(b * k);
  return u <= v ? [u, v] : [v, u];
}

/**
 * A brush over `target`: drag across it to select a range of the x scale;
 * a click without a drag, or Escape, clears it. The brush lies over the
 * target (in its parent, made a positioning box if it is not one), so the
 * target gets no pointer events while the brush is there. `set` draws a
 * range another widget chose without calling the handler.
 */
export function brush(o: BrushOptions): Brush {
  injectStyle('mkit-controls', CSS);
  const parent = o.target.parentElement;
  if (!parent) throw new Error('the brush target has no parent');
  if (getComputedStyle(parent).position === 'static') parent.style.position = 'relative';
  const band = h('div', { class: 'mkit-brush-band', hidden: true });
  const el = h(
    'div',
    { class: 'mkit-brush', tabindex: 0, role: 'slider', 'aria-label': o.label ?? 'Brush' },
    band,
  );
  parent.append(el);
  let range: [number, number] | null = null;
  // A getter may have no scale yet, before the plot first draws.
  const sx = (): BrushScale | null =>
    'invert' in o.scale ? o.scale : (o.scale as () => BrushScale | null)();
  const box = () => {
    const t = o.target.getBoundingClientRect();
    const p = parent.getBoundingClientRect();
    return {
      left: t.left - p.left + parent.scrollLeft,
      top: t.top - p.top + parent.scrollTop,
      w: t.width,
      h: t.height,
    };
  };
  const units = (cssWidth: number) => o.width ?? cssWidth;
  const draw = () => {
    const b = box();
    Object.assign(el.style, {
      left: `${b.left}px`,
      top: `${b.top}px`,
      width: `${b.w}px`,
      height: `${b.h}px`,
    });
    band.hidden = range === null;
    if (!range || b.w <= 0) return;
    const k = b.w / units(b.w);
    const x = sx();
    if (!x) return;
    const x0 = x(range[0]) * k;
    const x1 = x(range[1]) * k;
    const lo = Math.max(0, Math.min(x0, x1));
    const hi = Math.min(b.w, Math.max(x0, x1));
    Object.assign(band.style, { left: `${lo}px`, width: `${Math.max(1, hi - lo)}px` });
    el.setAttribute('aria-valuetext', `${range[0]} to ${range[1]}`);
  };
  const set = (r: [number, number] | null) => {
    range = r ? [Math.min(r[0], r[1]), Math.max(r[0], r[1])] : null;
    if (!range) el.removeAttribute('aria-valuetext');
    draw();
  };
  let start: number | null = null;
  let frame = 0;
  const tell = () => {
    frame = 0;
    o.onBrush?.(range);
  };
  const local = (e: PointerEvent) => e.clientX - el.getBoundingClientRect().left;
  el.addEventListener('pointerdown', (e) => {
    if (e.button !== 0) return;
    start = local(e);
    el.setPointerCapture(e.pointerId);
    e.preventDefault();
  });
  el.addEventListener('pointermove', (e) => {
    if (start === null) return;
    const x = local(e);
    if (Math.abs(x - start) < 3) return;
    const w = el.getBoundingClientRect().width;
    const at = (v: number) => Math.min(w, Math.max(0, v));
    const scale = sx();
    if (!scale) return;
    set(brushRange(at(start), at(x), w, units(w), scale));
    if (!frame) frame = requestAnimationFrame(tell);
  });
  const end = (e: PointerEvent) => {
    if (start === null) return;
    const moved = Math.abs(local(e) - start) >= 3;
    start = null;
    if (!moved) set(null);
    cancelAnimationFrame(frame);
    tell();
  };
  el.addEventListener('pointerup', end);
  el.addEventListener('pointercancel', end);
  el.addEventListener('keydown', (e) => {
    if (e.key !== 'Escape' || range === null) return;
    set(null);
    tell();
  });
  new ResizeObserver(draw).observe(o.target);
  draw();
  return { el, value: () => range, set };
}
