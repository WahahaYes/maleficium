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
- `brush({target, scale, width?, onBrush?, label?}): Control<[number, number] | null>`: drag across `target` (a canvas, an SVG or any box) to select a range of the x `scale` (or of the scale a function returns, for a plot that rebuilds it as it resizes; call `set(value())` after redrawing); a click or Escape clears it. `width` is the target's width in the scale's units (a canvas's `width`), when that is not its CSS width. `onBrush` gets `[low, high]` in data values, or null. The brush lies over the target, which then gets no pointer events. Pass the value to the bridge's `select` to share it as a document selection.
- `brushRange(a, b, cssWidth, width, scale)`: the data range between two pointer positions.

```ts
const f = mkit.controls.slider({ label: 'Gain', min: 0, max: 1, step: 0.1, onInput: draw });
document.body.append(f.el);
const b = mkit.controls.brush({ target: canvas, scale: x, width: canvas.width, onBrush: share });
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

- `plate(parent?, {inset?})`: paints the document on the figure plate (background, ink, font), with the plate's padding unless `inset: false` (content that runs to the frame's edges, as `video@1` and `plotly@1` do).
- `stack(...children)`, `row(...children)`, `grid(children, minWidth?)`, `panel(title, ...children)`, `split(main, side, sideWidth?)`: containers; `row` wraps, `grid` collapses to one column, `split` goes side by side above 560 px.
- `plotArea(width, height, margin?): PlotArea`: the inner rectangle (`left`, `top`, `innerWidth`, `innerHeight`).
- `heightFor(width, ratio?, min?, max?)`: a height for a width.
- `onWidth(el, cb): () => void`: calls `cb(width)` now and when the width changes, not the height.

```ts
mkit.layout.plate();
mkit.layout.onWidth(host, (w) => draw(w, mkit.layout.heightFor(w)));
```

## chart

Needs `tooltip`. Vega and Vega-Lite for a widget: it carries both libraries (about 800 KB, stored once per bundle however many widgets list it). Never evals and never fetches. `chart@1` is a shell over it.

- `resolveData(spec, sources)`: the spec with each `data.url` naming a source file replaced by that file's rows (CSV, TSV or JSON).
- `compileSpec(spec, tokens, size?)`: a Vega spec from Vega-Lite (or Vega), themed from the `--m-*` tokens, at `{width, height}`.
- `createView(vegaSpec, renderer?)`: a Vega `View` (`'svg'`, `'canvas'` or `'none'`), with the expression interpreter and no loader.
- `parseSpec(source)`, `parseScale(v)`, `csvRows(text)`, `themeConfig(tokens)`.
- `tooltipContent(value)`: what a Vega tooltip value shows, for `mkit.tooltip`.

```ts
const view = mkit.chart.createView(
  mkit.chart.compileSpec(spec, theme.tokens, { width, height }),
  'svg',
);
const tip = mkit.tooltip.tooltip();
view.tooltip((_h, e, _i, v) => tip.show(mkit.chart.tooltipContent(v), e.clientX, e.clientY));
view.initialize(host);
await view.runAsync();
```

## table

A typed table from CSV: build, sort, filter and format, with no DOM. `table@1` is a shell over it.

- `buildTable(csv): Table`: columns with their inferred kinds, and typed cells; `findColumn(columns, name)`.
- `resolveOptions(raw)`: `table@1`'s options checked, as `{sort, filter, columns, format, maxRows}` or an error.
- `visibleColumns(table, names)`, `formatsByColumn(table, format)`, `formatCell(cell, format)`.
- `compileFilter(text, columns)`, `visibleRows(table, {sort, filter}): number[]`: the row indices shown, in order (a stable sort, empty cells last).

```ts
const t = mkit.table.buildTable(csv);
const rows = mkit.table.visibleRows(t, {
  sort: { column: 'score', descending: true },
  filter: 'ours',
});
```

## scene3d

three.js for a widget, and the one module it rides in (about 810 KB, stored once per bundle). Needs WebGL: declare `capabilities.webgl`. `model@1` is a shell over it.

- `THREE`: the whole three.js core; `GLTFLoader` and `OrbitControls` beside it.
- `checkGlb(bytes)`: why a `.glb` cannot load offline (not a glb, a decoder extension the sandbox lacks), or null.
- `frame(radius, fovDeg, aspect)`: the camera distance and clip planes that fit a bounding sphere; `clip(distance, radius)`.
- `parseCamera(v)`, `parseSize(v)`, `parseBackground(v)`: `model@1`'s `camera`, `size` and `background` options.

```ts
const { Scene, PerspectiveCamera, WebGLRenderer } = mkit.scene3d.THREE;
const why = mkit.scene3d.checkGlb(bytes);
new mkit.scene3d.GLTFLoader().parse(bytes, '', (gltf) => scene.add(gltf.scene));
```

## plotly

plotly.js for a widget, with the traces it draws offline as SVG (`TRACES`: no WebGL traces, no maps), about 1.7 MB, stored once per bundle. `plotly@1` is a shell over it.

- `Plotly`: plotly.js (`Plotly.newPlot`, `Plotly.toImage`, and the rest of its API).
- `parseFigure(text)`: a figure's `{data, layout}`, refusing traces outside `TRACES`.
- `themeTemplate(tokens)`, `themed(figure, tokens, template)`: the figure in the `--m-*` theme (`template` `paper`), or as it is (`figure`); `mix(color, alpha)`.
- `parseTemplate(v)`, `parseScale(v)`: `plotly@1`'s `template` and `scale` options.

```ts
const fig = mkit.plotly.themed(mkit.plotly.parseFigure(text), theme.tokens, 'paper');
await mkit.plotly.Plotly.newPlot(host, fig.data, fig.layout, { displaylogo: false });
```

## Motion

The kit has no animation module: a widget animates with what the browser gives it, since it loads no library from a CDN, and a vendored one must carry a licence from the allowlist (GSAP's does not). CSS transitions and `@keyframes`, SMIL `<animate>`, a stroke drawn on with `pathLength="1"` and `stroke-dashoffset`, CSS `offset-path`, and `element.animate()` all work in a widget.

- Animate `transform` and `opacity`. Animating size, position, shadows or filters makes the browser lay out or repaint each frame, in every frame on the page.
- Under `prefers-reduced-motion: reduce`, drop large movement and loops, and keep short fades and motion that carries meaning. A widget's frame sees the reader's setting.
- Report `loaded` once the view has settled. A `render` poster and `runtime_read` `render` take their picture when `loaded` arrives, so a widget that animates in must finish first, or draw its final state at once when reduced motion is on.
