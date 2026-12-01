// m-kit chart: Vega and Vega-Lite for a widget, free of the DOM so unit
// tests render the fixture spec in node. Resolve a spec's data against the
// widget's sources, theme and compile it, and build a Vega view that never
// evals and never touches the network. chart@1 is a shell over it.
import { compile, type TopLevelSpec } from 'vega-lite';
import { View, parse, loader, type Spec } from 'vega';
import { expressionInterpreter } from 'vega-interpreter';
import { parseCsv, toNumber } from '../csv';
import type { SourceBytes } from '../bridge';
import { contentOf, type TipContent } from './tooltip';

type Json = Record<string, unknown>;
const isObject = (v: unknown): v is Json =>
  typeof v === 'object' && v !== null && !Array.isArray(v);

/** Rows of a CSV/TSV text as objects, with plain decimals turned into numbers. */
export function csvRows(text: string): Json[] {
  const { header, rows } = parseCsv(text);
  return rows.map((r) => {
    const o: Json = {};
    header.forEach((h, i) => {
      const n = toNumber(r[i]);
      o[h] = n !== null ? n : r[i];
    });
    return o;
  });
}

function rowsFor(src: SourceBytes, format: unknown): Json[] {
  const text = new TextDecoder('utf-8').decode(src.bytes);
  const type = isObject(format) && typeof format.type === 'string' ? format.type : '';
  const name = src.name.toLowerCase();
  if (type === 'json' || (type === '' && (name.endsWith('.json') || src.mime.includes('json')))) {
    const v: unknown = JSON.parse(text);
    if (!Array.isArray(v)) throw new Error(`"${src.name}" is not a JSON array`);
    return v.filter(isObject);
  }
  if (type === 'tsv' || name.endsWith('.tsv')) {
    const { header, rows } = parseCsv(text, '\t');
    return rows.map((r) => Object.fromEntries(header.map((h, i) => [h, toNumber(r[i]) ?? r[i]])));
  }
  return csvRows(text);
}

/**
 * Returns the spec with every `data: {url}` replaced by the matching source's
 * rows, so nothing is fetched. A url matches a source by role or by file name
 * (its last path segment). A url that matches none is an error: a runtime has
 * no network and cannot read files.
 */
export function resolveData(spec: unknown, sources: Record<string, SourceBytes>): Json {
  if (!isObject(spec)) throw new Error('the chart spec is not a JSON object');
  const find = (url: string): SourceBytes => {
    const base = url.split('/').pop() ?? url;
    const hit = Object.entries(sources).find(
      ([role, s]) => role !== 'spec' && (role === url || s.name === url || s.name === base),
    );
    if (!hit) throw new Error(`data "${url}" is not one of the widget's sources`);
    return hit[1];
  };
  const walk = (v: unknown): unknown => {
    if (Array.isArray(v)) return v.map(walk);
    if (!isObject(v)) return v;
    const out: Json = {};
    for (const [k, val] of Object.entries(v)) {
      if (k === 'data' && isObject(val) && typeof val.url === 'string') {
        const rest: Json = { ...val };
        delete rest.url;
        delete rest.format;
        out[k] = { ...rest, values: rowsFor(find(val.url), val.format) };
      } else out[k] = walk(val);
    }
    return out;
  };
  return walk(spec) as Json;
}

export interface Tokens {
  [name: string]: string;
}

/** The tokens' values for `names`, or null when any is missing. */
function all(tokens: Tokens, names: string[]): string[] | null {
  const v = names.map((n) => tokens[n]);
  return v.every((x) => typeof x === 'string' && x !== '') ? v : null;
}

const CATEGORICAL = [1, 2, 3, 4, 5, 6, 7, 8].map((i) => `--m-cat-${i}`);
const SEQUENTIAL = [1, 2, 3, 4, 5].map((i) => `--m-seq-${i}`);
const DIVERGING = ['--m-div-low', '--m-div-mid', '--m-div-high'];

/**
 * A Vega-Lite `config` from the theme tokens, so the chart matches the
 * paper. Everything is painted on the figure plate (`--m-figure-bg`) in the
 * plate's own ink and accent, which the theme chose to read on it; axes and
 * grid are that ink, thinned. Marks hover a tooltip of their encoded fields.
 */
export function themeConfig(tokens: Tokens): Json {
  const bg = tokens['--m-figure-bg'];
  const ink = tokens['--m-figure-ink'];
  const accent = tokens['--m-figure-accent'];
  const font = tokens['--m-font-body'];
  const axis: Json = {};
  if (ink) {
    Object.assign(axis, {
      labelColor: ink,
      titleColor: ink,
      domainColor: ink,
      domainOpacity: 0.5,
      tickColor: ink,
      tickOpacity: 0.5,
      gridColor: ink,
      gridOpacity: 0.12,
    });
  }
  if (font) Object.assign(axis, { labelFont: font, titleFont: font });
  const config: Json = { axis, background: bg ?? null };
  if (ink) {
    config.legend = {
      labelColor: ink,
      titleColor: ink,
      ...(font ? { labelFont: font, titleFont: font } : {}),
    };
    config.title = { color: ink, ...(font ? { font } : {}) };
    config.header = { labelColor: ink, titleColor: ink };
    config.text = { color: ink };
    // The plot frame, in the ink like the axes (Vega's own grey glares on a dark plate).
    config.view = { stroke: ink, strokeOpacity: 0.15 };
  }
  config.mark = { tooltip: { content: 'encoding' }, ...(accent ? { color: accent } : {}) };
  const range: Json = {};
  const cat = all(tokens, CATEGORICAL);
  if (cat) range.category = cat;
  const seq = all(tokens, SEQUENTIAL);
  if (seq) Object.assign(range, { ramp: seq, heatmap: seq, ordinal: seq });
  const div = all(tokens, DIVERGING);
  if (div) range.diverging = div;
  if (Object.keys(range).length) config.range = range;
  return config;
}

export interface Size {
  width: number;
  height: number;
}

const COMPOSED = ['facet', 'repeat', 'concat', 'hconcat', 'vconcat'];

/** Compiles Vega-Lite to Vega, filling the frame when the spec pins no size. */
export function compileSpec(spec: Json, tokens: Tokens, size?: Size): Spec {
  const vl: Json = { ...spec };
  const composed = COMPOSED.some((k) => k in vl);
  if (size && !composed) {
    // `fit` with `contains: padding` sizes the whole view, axes included.
    if (vl.width === undefined) vl.width = Math.max(50, Math.floor(size.width));
    if (vl.height === undefined) vl.height = Math.max(50, Math.floor(size.height));
    if (vl.autosize === undefined) vl.autosize = { type: 'fit', contains: 'padding' };
  }
  const config = { ...themeConfig(tokens), ...(isObject(vl.config) ? vl.config : {}) };
  return compile(vl as unknown as TopLevelSpec, { config }).spec;
}

/** A loader that refuses everything: a widget has no network (connect-src 'none'). */
function offlineLoader() {
  const l = loader();
  l.load = () => Promise.reject(new Error('this widget cannot load files or URLs'));
  l.sanitize = (uri: string) =>
    uri.startsWith('data:')
      ? Promise.resolve({ href: uri })
      : Promise.reject(new Error('this widget cannot load files or URLs'));
  return l;
}

/**
 * A Vega view for the compiled spec. `ast: true` plus the interpreter means
 * expressions run without `eval` or `new Function`, which the sandbox's CSP
 * forbids.
 */
export function createView(vega: Spec, renderer: 'none' | 'svg' | 'canvas' = 'none'): View {
  const runtime = parse(vega, undefined, { ast: true });
  return new View(runtime, {
    expr: expressionInterpreter,
    loader: offlineLoader(),
    renderer,
  });
}

/** Parses the spec source bytes. */
export function parseSpec(src: SourceBytes): unknown {
  return JSON.parse(new TextDecoder('utf-8').decode(src.bytes));
}

/** The `scale` option: snapshot pixels per CSS pixel, above 0 and at most 8; 1 otherwise. */
export function parseScale(v: unknown): number {
  const n = typeof v === 'number' ? v : typeof v === 'string' ? Number(v) : NaN;
  return Number.isFinite(n) && n > 0 && n <= 8 ? n : 1;
}

/**
 * What a Vega tooltip value shows (`view.tooltip`'s value): nothing for no
 * value, a lone value as the title, an object's plain fields as rows, with
 * dates as ISO text. See m-kit tooltip for the limits.
 */
export function tooltipContent(value: unknown): TipContent | null {
  const plain = (v: unknown) => (v instanceof Date ? v.toISOString() : v);
  if (value === null || value === undefined || value === '') return null;
  if (typeof value === 'object' && !Array.isArray(value) && !(value instanceof Date)) {
    const fields = Object.entries(value as Json).map(([k, v]) => [k, plain(v)]);
    return contentOf(Object.fromEntries(fields));
  }
  return contentOf({ title: plain(value) });
}

/**
 * A Vega-Lite selection param's value as a document selection of `kind`:
 * a point selection on one field gives its keys, an interval on one
 * encoding its `[low, high]`, an empty one null. Undefined when the value
 * has another shape (several fields, or values that are not keys or numbers).
 */
export function selectionOf(
  kind: 'keys' | 'interval',
  value: unknown,
): (string | number)[] | [number, number] | null | undefined {
  if (!isObject(value)) return value === null || value === undefined ? null : undefined;
  const fields = Object.keys(value).filter((k) => k !== 'vlPoint');
  if (fields.length === 0) return null;
  if (fields.length !== 1) return undefined;
  const got = value[fields[0]];
  if (!Array.isArray(got)) return undefined;
  const key = (x: unknown) => (x instanceof Date ? x.getTime() : x);
  const vals = got.map(key);
  if (kind === 'interval') {
    if (vals.length !== 2 || !vals.every((x) => typeof x === 'number' && Number.isFinite(x)))
      return undefined;
    const [a, b] = vals as number[];
    return a <= b ? [a, b] : [b, a];
  }
  const ok = (x: unknown) =>
    (typeof x === 'number' && Number.isFinite(x)) || (typeof x === 'string' && x.length <= 200);
  if (vals.length > 1000 || !vals.every(ok)) return undefined;
  return vals as (string | number)[];
}
