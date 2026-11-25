// m-kit `scales`: maps from data values to pixels or colours. Pure: no DOM.

/** A continuous map from a numeric domain to a numeric range. */
export interface Scale {
  (value: number): number;
  /** The pixel (or range) value back to a data value. */
  invert(position: number): number;
  domain: [number, number];
  range: [number, number];
  /** About `count` round tick values inside the domain. */
  ticks(count?: number): number[];
}

export interface ScaleOptions {
  domain: [number, number];
  range: [number, number];
  /** Hold results inside the range (default false). */
  clamp?: boolean;
}

/** Round tick values between `lo` and `hi` (about `count` of them, steps of 1, 2 or 5 times a power of ten). */
export function niceTicks(lo: number, hi: number, count = 5): number[] {
  if (!Number.isFinite(lo) || !Number.isFinite(hi) || count < 1) return [];
  if (lo > hi) [lo, hi] = [hi, lo];
  if (lo === hi) return [lo];
  const raw = (hi - lo) / count;
  const pow = Math.pow(10, Math.floor(Math.log10(raw)));
  const err = raw / pow;
  const step = pow * (err >= 7.5 ? 10 : err >= 3.5 ? 5 : err >= 1.5 ? 2 : 1);
  const out: number[] = [];
  const first = Math.ceil(lo / step - 1e-9);
  const last = Math.floor(hi / step + 1e-9);
  for (let i = first; i <= last; i++) out.push(Number((i * step).toPrecision(12)));
  return out;
}

/** The domain widened to the round values just outside it, so ticks land on its ends. */
export function niceDomain(lo: number, hi: number, count = 5): [number, number] {
  if (lo === hi) return [lo - 1, hi + 1];
  const t = niceTicks(lo, hi, count);
  if (t.length < 2) return [lo, hi];
  const step = t[1] - t[0];
  return [Math.floor(lo / step + 1e-9) * step, Math.ceil(hi / step - 1e-9) * step];
}

function finish(
  fwd: (v: number) => number,
  inv: (p: number) => number,
  o: ScaleOptions,
  ticks: (count: number) => number[],
): Scale {
  const [r0, r1] = o.range;
  const lo = Math.min(r0, r1);
  const hi = Math.max(r0, r1);
  const f = (v: number): number => {
    const p = fwd(v);
    return o.clamp ? Math.min(hi, Math.max(lo, p)) : p;
  };
  const scale = f as Scale;
  scale.invert = (p) => inv(p);
  scale.domain = [...o.domain];
  scale.range = [...o.range];
  scale.ticks = (count = 5) => ticks(count);
  return scale;
}

/** A straight-line scale. A zero-width domain maps everything to the range's middle. */
export function linear(o: ScaleOptions): Scale {
  const [d0, d1] = o.domain;
  const [r0, r1] = o.range;
  const k = d1 === d0 ? 0 : (r1 - r0) / (d1 - d0);
  return finish(
    (v) => (d1 === d0 ? (r0 + r1) / 2 : r0 + (v - d0) * k),
    (p) => (k === 0 ? d0 : d0 + (p - r0) / k),
    o,
    (n) => niceTicks(d0, d1, n),
  );
}

/** A logarithmic scale (base 10 ticks); the domain must be above zero. */
export function log(o: ScaleOptions): Scale {
  const [d0, d1] = o.domain;
  if (!(d0 > 0 && d1 > 0)) throw new Error('a log scale needs a domain above zero');
  const inner = linear({ ...o, domain: [Math.log10(d0), Math.log10(d1)], clamp: false });
  return finish(
    (v) => inner(Math.log10(v)),
    (p) => Math.pow(10, inner.invert(p)),
    o,
    (n) => {
      const a = Math.floor(Math.log10(Math.min(d0, d1)));
      const b = Math.ceil(Math.log10(Math.max(d0, d1)));
      const out: number[] = [];
      for (let e = a; e <= b; e++) {
        for (const m of b - a > n ? [1] : [1, 2, 5]) {
          const v = m * Math.pow(10, e);
          if (v >= Math.min(d0, d1) && v <= Math.max(d0, d1)) out.push(v);
        }
      }
      return out;
    },
  );
}

/** A scale from category names to evenly spaced bands. */
export interface BandScale {
  (key: string): number;
  domain: string[];
  range: [number, number];
  /** The width of one band. */
  bandwidth: number;
  /** The middle of a key's band. */
  center(key: string): number;
}

/** Bands for `domain` across `range`; `padding` (0 to 0.9) is the share of each step left empty. */
export function band(domain: string[], range: [number, number], padding = 0.1): BandScale {
  const n = domain.length;
  const p = Math.min(0.9, Math.max(0, padding));
  const step = n === 0 ? 0 : (range[1] - range[0]) / n;
  const bandwidth = Math.abs(step) * (1 - p);
  const index = new Map(domain.map((k, i) => [k, i]));
  const start = (key: string): number => {
    const i = index.get(key);
    if (i === undefined) return NaN;
    return range[0] + step * i + (step - Math.sign(step) * bandwidth) / 2;
  };
  const scale = start as BandScale;
  scale.domain = [...domain];
  scale.range = [...range];
  scale.bandwidth = bandwidth;
  scale.center = (key) => start(key) + (Math.sign(step) * bandwidth) / 2;
  return scale;
}

/** The categorical palette: one CSS colour (a `--m-cat-*` token) per key, in order, cycling after 8. */
export function categorical(domain: string[]): (key: string) => string {
  const index = new Map(domain.map((k, i) => [k, i]));
  return (key) => `var(--m-cat-${((index.get(key) ?? 0) % 8) + 1})`;
}

/**
 * The sequential palette: a CSS colour for a value in `domain`, blended
 * between the `--m-seq-*` tokens with `color-mix`. For CSS and SVG paint.
 */
export function sequential(domain: [number, number]): (value: number) => string {
  const [d0, d1] = domain;
  return (value) => {
    const t = d1 === d0 ? 0 : Math.min(1, Math.max(0, (value - d0) / (d1 - d0)));
    const x = t * 4;
    const i = Math.min(3, Math.floor(x));
    const pct = Math.round((x - i) * 100);
    if (pct === 0) return `var(--m-seq-${i + 1})`;
    return `color-mix(in srgb, var(--m-seq-${i + 2}) ${pct}%, var(--m-seq-${i + 1}))`;
  };
}

/** The diverging palette: low token below `mid`, high token above, the middle token at `mid`. */
export function diverging(domain: [number, number], mid = 0): (value: number) => string {
  const [d0, d1] = domain;
  return (value) => {
    const side = value < mid ? '--m-div-low' : '--m-div-high';
    const far = value < mid ? mid - d0 : d1 - mid;
    const t = far === 0 ? 0 : Math.min(1, Math.abs(value - mid) / far);
    const pct = Math.round(t * 100);
    return `color-mix(in srgb, var(${side}) ${pct}%, var(--m-div-mid))`;
  };
}

/** A short tick label: at most 4 decimals, grouped exponent for very large or small values. */
export function formatNumber(v: number): string {
  if (!Number.isFinite(v)) return String(v);
  if (v === 0) return '0';
  const a = Math.abs(v);
  if (a >= 1e6 || a < 1e-3) return v.toExponential(1).replace('+', '');
  return String(Number(v.toFixed(4)));
}
