# m-kit modules

The shared widget kit (`m-kit@1`): small typed modules a custom runtime lists in `runtime.json` under `kit.modules`. Each is one file under `embed-runtime/src/kit/` and appears as the global `mkit.<name>` in the widget frame. A module may use another (`axes` uses `scales`); the dependency is loaded first.

All styling comes from the `--m-*` theme tokens (figure plate tokens for widget content, tooltip tokens for tooltips), so a module is right in light and dark with no per-mode code. Modules add their own scoped `<style>` once, fetch nothing and use no `eval`. Colours that modules return are CSS values (`var(--m-cat-1)`, `color-mix(...)`) for CSS and SVG paint; they repaint on a theme change without a redraw.

## scales

Pure maps from data to pixels or colours.

- `linear({domain, range, clamp?}): Scale` and `log(...)`: `scale(v)`, `.invert(p)`, `.ticks(n)`, `.domain`, `.range`.
- `band(keys, range, padding?): BandScale`: `band(key)`, `.center(key)`, `.bandwidth`.
- `niceTicks(lo, hi, n?)`, `niceDomain(lo, hi, n?)`, `formatNumber(v)`.
- `categorical(keys)(key)`, `sequential([lo, hi])(v)`, `diverging([lo, hi], mid?)(v)`: CSS colours from the palette tokens.

```ts
const x = mkit.scales.linear({ domain: [0, 10], range: [0, 300] });
const color = mkit.scales.categorical(['a', 'b']); // color('a') -> 'var(--m-cat-1)'
```

## axes

Needs `scales`. SVG axes in the figure ink.

- `axis({scale, side, offset?, ticks?, format?, label?, grid?}): SVGGElement`: `side` is `'bottom' | 'top' | 'left' | 'right'`; `offset` is where the line sits; `grid` is the grid-line length across the plot.
- `axisTicks(scale, count?, format?): {position, text}[]`: the ticks without drawing.
- `svgRoot(width, height): SVGSVGElement`: an SVG that scales down to its container.

```ts
const svg = mkit.axes.svgRoot(400, 240);
svg.append(mkit.axes.axis({ scale: x, side: 'bottom', offset: 200, label: 'time (s)' }));
```

## controls

Each control wraps a native element in a label. The first three return `Control<T>`: `{el, value(), set(v)}` (`set` does not call the handler).

- `slider({label, min, max, step?, value?, format?, onInput?}): Control<number>`
- `toggle({label, value?, onChange?}): Control<boolean>`
- `select({label, options, value?, onChange?}): Control<string>`; options are strings or `{value, label}`.
- `button({label, onClick?, primary?}): HTMLButtonElement`
- `snap(value, min, max, step?)`: clamps and snaps a value.

```ts
const f = mkit.controls.slider({ label: 'Gain', min: 0, max: 1, step: 0.1, onInput: draw });
document.body.append(f.el);
```

## legend

Needs `scales` (for `formatNumber`).

- `legend({items, title?, vertical?, onToggle?}): Legend`: `items` are `{label, color, key?}`; with `onToggle` the items hide and show and the handler gets the hidden keys. `Legend` is `{el, hidden(), setHidden(keys)}`.
- `colorbar({domain, color, title?, format?}): HTMLElement`: a ramp of `color` across `domain` (pass `sequential(domain)`).
- `toggleKey(hidden, key)`: the hidden set after one click.

```ts
const lg = mkit.legend.legend({ items: [{ label: 'a', color: color('a') }], onToggle: redraw });
```

## tooltip

Themed with the `--m-tooltip-*` tokens.

- `tooltip(parent?): Tooltip`: `{el, show(content, x, y), hide(), attach(target, resolve)}`. `attach` shows `resolve(event)` on pointer move and on focus; it returns a detach function. `content` is `{title?, rows?: [key, value][]}`; values are shown as text only.
- `contentOf(record): TipContent | null`: a record's `title` and plain fields as content.
- `place(x, y, w, h, vw, vh)`: where a tooltip of that size goes inside the viewport.

```ts
const tip = mkit.tooltip.tooltip();
tip.attach(rect, () => mkit.tooltip.contentOf({ title: 'Run 3', loss: 0.12 }));
```

## layout

The plate and flow containers, plot margins, and a width observer.

- `plate(parent?)`: paints the document on the figure plate (background, ink, font).
- `stack(...children)`, `row(...children)`, `grid(children, minWidth?)`, `panel(title, ...children)`, `split(main, side, sideWidth?)`: containers; `row` wraps, `grid` collapses to one column, `split` goes side by side above 560 px.
- `plotArea(width, height, margin?): PlotArea`: the inner rectangle (`left`, `top`, `innerWidth`, `innerHeight`).
- `heightFor(width, ratio?, min?, max?)`: a height for a width.
- `onWidth(el, cb): () => void`: calls `cb(width)` now and when the width changes, not the height.

```ts
mkit.layout.plate();
mkit.layout.onWidth(host, (w) => draw(w, mkit.layout.heightFor(w)));
```
