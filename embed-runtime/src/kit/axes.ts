// m-kit `axes`: SVG axes and grid lines for a scale, painted in the figure ink.
import { formatNumber, type BandScale, type Scale } from './scales';
import { s, injectStyle } from '../kit-internal/dom';

export type Side = 'bottom' | 'top' | 'left' | 'right';

export interface AxisOptions {
  /** A continuous scale or a band scale. */
  scale: Scale | BandScale;
  side: Side;
  /** Where the axis line sits, in the SVG's pixels (the plot's edge). Default 0. */
  offset?: number;
  /** About how many ticks a continuous scale gets (default 5). */
  ticks?: number;
  /** Tick label text (default `formatNumber`). */
  format?: (value: number) => string;
  /** The axis title. */
  label?: string;
  /** Grid lines across the plot, this long in pixels. */
  grid?: number;
}

export interface Tick {
  /** Position along the axis, in pixels. */
  position: number;
  text: string;
}

/** The ticks an axis would draw: positions and label text. */
export function axisTicks(
  scale: Scale | BandScale,
  count = 5,
  format: (v: number) => string = formatNumber,
): Tick[] {
  if ('bandwidth' in scale) {
    return scale.domain.map((k) => ({ position: scale.center(k), text: k }));
  }
  return scale.ticks(count).map((v) => ({ position: scale(v), text: format(v) }));
}

const CSS = `
.mkit-axis { font: var(--m-size-small, 13px) var(--m-font-body, system-ui, sans-serif); fill: var(--m-figure-ink); }
.mkit-axis .domain, .mkit-axis .tick line { stroke: color-mix(in srgb, var(--m-figure-ink) 55%, var(--m-figure-bg)); fill: none; }
.mkit-axis .tick .grid { stroke: color-mix(in srgb, var(--m-figure-ink) 12%, var(--m-figure-bg)); }
.mkit-axis .tick text { fill: color-mix(in srgb, var(--m-figure-ink) 80%, var(--m-figure-bg)); font-variant-numeric: tabular-nums; }
.mkit-axis .title { fill: var(--m-figure-ink); font-weight: 600; }
`;

const TICK = 5;

/**
 * An SVG `<g class="mkit-axis">` for the scale: the axis line, ticks, labels,
 * optional grid lines and title. Append it to an `<svg>`; the line spans the
 * scale's range.
 */
export function axis(o: AxisOptions): SVGGElement {
  injectStyle('mkit-axes', CSS);
  const { side } = o;
  const horizontal = side === 'bottom' || side === 'top';
  const sign = side === 'bottom' || side === 'right' ? 1 : -1;
  const off = o.offset ?? 0;
  const [r0, r1] = o.scale.range;
  const g = s('g', { class: 'mkit-axis' });
  const at = (pos: number, along: number): [number, number] =>
    horizontal ? [pos, along] : [along, pos];
  const [x1, y1] = at(r0, off);
  const [x2, y2] = at(r1, off);
  g.append(s('line', { class: 'domain', x1, y1, x2, y2 }));
  for (const t of axisTicks(o.scale, o.ticks, o.format)) {
    const tick = s('g', { class: 'tick' });
    const [ax, ay] = at(t.position, off);
    const [bx, by] = at(t.position, off + sign * TICK);
    tick.append(s('line', { x1: ax, y1: ay, x2: bx, y2: by }));
    if (o.grid) {
      const [gx, gy] = at(t.position, off - sign * o.grid);
      tick.append(s('line', { class: 'grid', x1: ax, y1: ay, x2: gx, y2: gy }));
    }
    const [tx, ty] = at(t.position, off + sign * (TICK + 3));
    tick.append(
      s(
        'text',
        {
          x: tx,
          y: ty,
          'text-anchor': horizontal ? 'middle' : side === 'left' ? 'end' : 'start',
          'dominant-baseline': horizontal ? (side === 'bottom' ? 'hanging' : 'auto') : 'central',
        },
        t.text,
      ),
    );
    g.append(tick);
  }
  if (o.label) {
    const mid = (r0 + r1) / 2;
    const dist = sign * 40;
    const [lx, ly] = at(mid, off + dist);
    const rotate = horizontal ? undefined : `rotate(${sign < 0 ? -90 : 90} ${lx} ${ly})`;
    g.append(
      s(
        'text',
        {
          class: 'title',
          x: lx,
          y: ly,
          'text-anchor': 'middle',
          'dominant-baseline': 'central',
          transform: rotate,
        },
        o.label,
      ),
    );
  }
  return g;
}

/** An `<svg>` of the given size with a `viewBox`, so it scales with its container's width. */
export function svgRoot(width: number, height: number): SVGSVGElement {
  const el = s('svg', {
    viewBox: `0 0 ${width} ${height}`,
    width,
    height,
    role: 'img',
  });
  el.style.maxWidth = '100%';
  el.style.height = 'auto';
  el.style.display = 'block';
  return el;
}
