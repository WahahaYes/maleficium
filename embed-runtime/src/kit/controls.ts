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
