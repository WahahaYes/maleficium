// The chart runtime's chart part (`chart@1`, main.js in its package), a
// shell over the kit: renders the widget's Vega-Lite spec, with the data
// files it names, from bytes delivered in `init`, through m-kit chart (Vega
// rides there). Option: `scale`, the snapshot's pixels per CSS pixel. Marks
// hover the tooltip part (./tooltip.ts). Each document param the widget binds
// (protocol 2) sets the spec's param, a Vega signal, of its local name.
// Its selections `select` (keys) and `brush` (an interval), when bound, go
// both ways: a spec whose param of that name is a Vega-Lite selection sets
// the document's selection as the reader picks (a point selection's one
// field, an interval's one encoding); any other spec param of that name
// follows the document's (an array of keys, `[low, high]`, or null).
import {
  applyTheme,
  select,
  startBridge,
  status,
  type Init,
  type ParamValue,
  type SelectionValue,
  type Theme,
} from '../bridge';
import {
  compileSpec,
  createView,
  parseScale,
  parseSpec,
  resolveData,
  selectionOf,
} from '../kit/chart';
import type { View } from 'vega';

const host = document.getElementById('chart') as HTMLElement;
/** The tooltip part (./tooltip.ts, tooltip.js in the package), which runs first. */
interface ChartTooltip {
  handler(h: unknown, event: MouseEvent, item: unknown, value: unknown): void;
  hide(): void;
}
const tip = (globalThis as unknown as { chartTooltip: ChartTooltip }).chartTooltip;
host.addEventListener('mouseleave', tip.hide);

let spec: Record<string, unknown> | null = null;
let theme: Theme | null = null;
let view: View | null = null;
let scale = 1;
/** The bound params' current values, by local name. */
const bound: Record<string, ParamValue> = {};
/** The bound selections: their kinds and the document's current values, by local name. */
const selections: Record<string, { kind: 'keys' | 'interval'; value: SelectionValue }> = {};
/** The compiled spec's dataset names, to tell a selection param (`<name>_store`) from a plain one. */
let datasets = new Set<string>();
const unknownSignals = new Set<string>();
// The plot keeps the shape the frame had when the widget started: the
// poster's in the reader, the poster box itself when rendering a poster.
// The bound inputs flow under it and the frame grows to hold them.
let aspect = 0;
let drawnWidth = 0;
const MIN_PLOT = 160;

function fail(message: string): void {
  host.textContent = '';
  const d = document.createElement('div');
  d.className = 'msg';
  d.textContent = message;
  host.append(d);
  status('error', message);
}

async function draw(): Promise<boolean> {
  if (!spec || !theme) return false;
  tip.hide();
  view?.finalize();
  host.textContent = '';
  const width = host.clientWidth;
  drawnWidth = width;
  const size = { width, height: Math.max(MIN_PLOT, Math.round(width / aspect)) };
  const compiled = compileSpec(spec, theme.tokens, size);
  datasets = new Set((compiled.data ?? []).map((d) => d.name));
  view = createView(compiled, 'svg');
  view.tooltip(tip.handler);
  view.initialize(host);
  for (const [name, value] of Object.entries(bound)) setSignal(view, name, value);
  for (const [name, s] of Object.entries(selections)) {
    if (!picks(name)) setSignal(view, name, s.value as unknown as ParamValue);
    else listenSelection(view, name, s.kind);
  }
  await view.runAsync();
  return true;
}

/** Whether the spec's param `name` is a selection the reader makes. */
function picks(name: string): boolean {
  return datasets.has(`${name}_store`);
}

const misfits = new Set<string>();
/** Tells the document each change of the spec's selection `name`. */
function listenSelection(v: View, name: string, kind: 'keys' | 'interval'): void {
  v.addSignalListener(name, (_n, raw) => {
    const value = selectionOf(kind, raw);
    if (value === undefined) {
      if (!misfits.has(name)) {
        misfits.add(name);
        console.warn(
          `chart: the spec's selection \`${name}\` is not ${kind === 'keys' ? 'a point selection on one field' : 'an interval on one encoding'}`,
        );
      }
      return;
    }
    selections[name].value = value;
    select(name, value);
  });
}

async function followSelection(name: string, value: SelectionValue): Promise<void> {
  if (!selections[name]) return;
  selections[name].value = value;
  // A spec that makes this selection itself keeps the reader's own pick.
  if (!view || picks(name)) return;
  setSignal(view, name, value as unknown as ParamValue);
  await view.runAsync();
  await capture();
}

/** Sets signal `name`; a spec without one warns once and is left alone. */
function setSignal(v: View, name: string, value: ParamValue): void {
  try {
    v.signal(name, value);
  } catch {
    if (unknownSignals.has(name)) return;
    unknownSignals.add(name);
    console.warn(`chart: the spec has no param \`${name}\` to bind`);
  }
}

async function follow(name: string, value: ParamValue): Promise<void> {
  bound[name] = value;
  if (!view) return;
  setSignal(view, name, value);
  await view.runAsync();
  await capture();
}

async function init(msg: Init): Promise<void> {
  const root = document.documentElement;
  if (!aspect) aspect = root.clientWidth / Math.max(root.clientHeight, 1) || 4 / 3;
  theme = msg.theme;
  scale = parseScale(msg.options.scale);
  for (const [name, p] of Object.entries(msg.params)) bound[name] = p.value;
  for (const [name, s] of Object.entries(msg.selections)) selections[name] = { ...s };
  applyTheme(theme);
  host.setAttribute('aria-label', msg.alt);
  status('loading');
  try {
    const src = msg.sources.spec;
    if (!src) return fail('the chart has no "spec" source');
    spec = resolveData(parseSpec(src), msg.sources);
    await draw();
    // A snapshot can be asked for as soon as `loaded` arrives: have one ready.
    await capture();
    status('loaded');
  } catch (err) {
    fail(err instanceof Error ? err.message : 'the chart failed to render');
  }
}

function snapshot(): string | null {
  // toCanvas is async; the bridge wants a string now, so serve the last frame.
  return lastPng;
}
let lastPng: string | null = null;
async function capture(): Promise<void> {
  if (view) lastPng = await view.toImageURL('png', scale);
}

startBridge({
  onInit: (m) => void init(m),
  onTheme: (t) => {
    theme = t;
    tip.hide();
    applyTheme(t);
    void draw().then(capture);
  },
  onSnapshot: snapshot,
  onParam: (name, value) => void follow(name, value),
  onSelection: (name, value) => void followSelection(name, value),
});
let resizeTimer = 0;
window.addEventListener('resize', () => {
  // Only a new width redraws: the height is ours, and follows from it.
  if (!spec || host.clientWidth === drawnWidth) return;
  window.clearTimeout(resizeTimer);
  resizeTimer = window.setTimeout(() => void draw().then(capture), 100);
});
