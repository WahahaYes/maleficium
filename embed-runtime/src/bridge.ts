// The widget bridge, the runtime side (docs/RUNTIMES.md, Bridge messages).
// The only channel between a widget frame and its host is postMessage. A
// runtime accepts a message only from window.parent, with mfw === 1 and a
// known type, and never trusts the shape of what it carries. Sources arrive
// as bytes in `init`; a runtime never fetches anything (connect-src 'none').
// `ready` lists the protocols this side speaks; the host answers in the
// highest both know. Protocol 2 adds document params: `init` carries the
// params the widget binds, the host sends `param` when one changes, and the
// widget sends `param-set` for one it owns. It adds document selections the
// same way: `init` carries the selections the widget binds, the host sends
// `selection` when another widget sets one, and the widget sends `select`.

export interface SourceBytes {
  name: string;
  mime: string;
  sha256: string;
  bytes: ArrayBuffer;
}

export interface Theme {
  mode: 'light' | 'dark';
  tokens: Record<string, string>;
}

/** One document param as a widget binds it, under its local name. */
export interface Param {
  value: ParamValue;
  /** Whether this widget owns the param and may set it. */
  writable: boolean;
  type: 'string' | 'number' | 'integer' | 'boolean';
  minimum?: number;
  maximum?: number;
  step?: number;
  enum?: string[];
}

export type ParamValue = string | number | boolean;

/**
 * A selection's value: a set of data keys (`keys`), one numeric range
 * `[low, high]` (`interval`), or null when nothing is selected.
 */
export type SelectionValue = (string | number)[] | [number, number] | null;

/** One document selection as a widget binds it, under its local name. */
export interface Selection {
  kind: 'keys' | 'interval';
  value: SelectionValue;
}

/** The most keys one selection holds. */
export const MAX_KEYS = 1000;

/** The protocols this side speaks, announced in `ready`. */
export const PROTOCOLS = [1, 2] as const;

export interface Init {
  protocol: 1 | 2;
  widgetId: string;
  runtime: string;
  alt: string;
  options: Record<string, unknown>;
  sources: Record<string, SourceBytes>;
  theme: Theme;
  /** Protocol 2: the document params this widget binds; empty in protocol 1. */
  params: Record<string, Param>;
  /** Protocol 2: the document selections this widget binds; empty in protocol 1. */
  selections: Record<string, Selection>;
}

const isObject = (v: unknown): v is Record<string, unknown> =>
  typeof v === 'object' && v !== null && !Array.isArray(v);

// Token values, the same allow-list the app checks the theme record with
// (src-tauri/core/src/theme.rs): a colour, a font-family list, a length,
// a number or one shadow, and nothing that can end a declaration, open a
// comment or name a resource (no ; braces < backslash, quotes outside a font name,
// url(), var(), calc() or other functions).
const NUM = String.raw`-?(?:\d{1,4}(?:\.\d{1,4})?|\.\d{1,4})`;
const LEN = String.raw`(?:0|${NUM}(?:px|rem|em|ch|pt|vw|vh|%))`;
const ARG = String.raw`(?:\d{1,3}(?:\.\d{1,4})?|\.\d{1,4})(?:%|deg)?`;
const COLOR = String.raw`(?:#(?:[0-9A-Fa-f]{3,4}|[0-9A-Fa-f]{6}|[0-9A-Fa-f]{8})|(?:rgb|rgba|hsl|hsla)\(${ARG}(?:(?:, ?| | ?/ ?)${ARG}){2,3}\))`;
const FONT_ITEM = String.raw`(?:"[A-Za-z0-9][A-Za-z0-9 -]{0,39}"|[A-Za-z][A-Za-z0-9-]{0,39})`;
const VALUE = new RegExp(
  [
    `^${COLOR}$`,
    `^${FONT_ITEM}(?:, ${FONT_ITEM}){0,7}$`,
    `^${LEN}$`,
    `^min\\(${LEN}, ?${LEN}\\)$`,
    String.raw`^(?:\d{1,3}(?:\.\d{1,4})?|\.\d{1,4})$`,
    `^(?:${LEN} ){2,4}${COLOR}$`,
    '^none$',
  ].join('|'),
);
/** The most tokens one message may set, and the longest value. */
const MAX_TOKENS = 128;
const MAX_VALUE = 200;

/** Whether `v` is an allowed token value. */
export function tokenValueOk(v: string): boolean {
  return v.length > 0 && v.length <= MAX_VALUE && VALUE.test(v);
}

/** Keeps only `--m-*` tokens whose values pass the allow-list; anything else is dropped. */
export function cleanTokens(v: unknown): Record<string, string> {
  const out: Record<string, string> = {};
  if (!isObject(v)) return out;
  for (const [k, val] of Object.entries(v)) {
    if (Object.keys(out).length >= MAX_TOKENS) break;
    if (/^--m-[a-z0-9-]{1,40}$/.test(k) && typeof val === 'string' && tokenValueOk(val)) {
      out[k] = val;
    }
  }
  return out;
}

export function parseTheme(v: unknown): Theme | null {
  if (!isObject(v) || (v.mode !== 'light' && v.mode !== 'dark')) return null;
  return { mode: v.mode, tokens: cleanTokens(v.tokens) };
}

const PARAM_TYPES = ['string', 'number', 'integer', 'boolean'];
const NAME = /^[a-z][a-z0-9]{0,23}$/;

/** A param value of the shape a host may send: a short string, a finite number or a boolean. */
export function paramValueOk(v: unknown): v is ParamValue {
  if (typeof v === 'boolean') return true;
  if (typeof v === 'number') return Number.isFinite(v);
  return typeof v === 'string' && v.length <= 200;
}

/** Validates protocol 2's `params` record; a malformed entry is dropped. */
export function parseParams(v: unknown): Record<string, Param> {
  const out: Record<string, Param> = {};
  if (!isObject(v)) return out;
  for (const [k, p] of Object.entries(v)) {
    if (!NAME.test(k) || !isObject(p) || !paramValueOk(p.value)) continue;
    if (typeof p.type !== 'string' || !PARAM_TYPES.includes(p.type)) continue;
    const num = (x: unknown) => (typeof x === 'number' && Number.isFinite(x) ? x : undefined);
    const param: Param = {
      value: p.value,
      writable: p.writable === true,
      type: p.type as Param['type'],
    };
    const [minimum, maximum, step] = [num(p.minimum), num(p.maximum), num(p.step)];
    if (minimum !== undefined) param.minimum = minimum;
    if (maximum !== undefined) param.maximum = maximum;
    if (step !== undefined) param.step = step;
    if (Array.isArray(p.enum) && p.enum.every((e) => typeof e === 'string')) param.enum = p.enum;
    out[k] = param;
  }
  return out;
}

/** Whether `v` is a value a selection of `kind` may hold. */
export function selectionValueOk(kind: Selection['kind'], v: unknown): v is SelectionValue {
  if (v === null) return true;
  if (!Array.isArray(v)) return false;
  if (kind === 'interval') {
    return (
      v.length === 2 &&
      v.every((x) => typeof x === 'number' && Number.isFinite(x)) &&
      (v[0] as number) <= (v[1] as number)
    );
  }
  return (
    v.length <= MAX_KEYS &&
    v.every(
      (x) =>
        (typeof x === 'number' && Number.isFinite(x)) || (typeof x === 'string' && x.length <= 200),
    )
  );
}

/** Validates protocol 2's `selections` record; a malformed entry is dropped. */
export function parseSelections(v: unknown): Record<string, Selection> {
  const out: Record<string, Selection> = {};
  if (!isObject(v)) return out;
  for (const [k, s] of Object.entries(v)) {
    if (!NAME.test(k) || !isObject(s)) continue;
    if (s.kind !== 'keys' && s.kind !== 'interval') continue;
    if (!selectionValueOk(s.kind, s.value)) continue;
    out[k] = { kind: s.kind, value: s.value };
  }
  return out;
}

/** Validates an `init` message body; null when its shape is wrong. */
export function parseInit(data: unknown): Init | null {
  if (!isObject(data) || data.type !== 'init') return null;
  if (data.protocol !== 1 && data.protocol !== 2) return null;
  const theme = parseTheme(data.theme);
  if (!theme || !isObject(data.sources)) return null;
  const sources: Record<string, SourceBytes> = {};
  for (const [role, s] of Object.entries(data.sources)) {
    if (!isObject(s) || !(s.bytes instanceof ArrayBuffer)) return null;
    sources[role] = {
      name: typeof s.name === 'string' ? s.name : role,
      mime: typeof s.mime === 'string' ? s.mime : '',
      sha256: typeof s.sha256 === 'string' ? s.sha256 : '',
      bytes: s.bytes,
    };
  }
  return {
    protocol: data.protocol,
    widgetId: typeof data.widgetId === 'string' ? data.widgetId : '',
    runtime: typeof data.runtime === 'string' ? data.runtime : '',
    alt: typeof data.alt === 'string' ? data.alt : '',
    options: isObject(data.options) ? data.options : {},
    sources,
    theme,
    params: data.protocol === 2 ? parseParams(data.params) : {},
    selections: data.protocol === 2 ? parseSelections(data.selections) : {},
  };
}

export function decodeText(s: SourceBytes): string {
  return new TextDecoder('utf-8').decode(s.bytes);
}

/** Applies every token as a custom property on :root and records the colour mode. */
export function applyTheme(theme: Theme): void {
  const root = document.documentElement;
  for (const [k, v] of Object.entries(theme.tokens)) root.style.setProperty(k, v);
  root.dataset.mode = theme.mode;
  root.style.colorScheme = theme.mode;
}

function post(msg: Record<string, unknown>): void {
  window.parent.postMessage({ mfw: 1, ...msg }, '*');
}

export function status(state: 'loading' | 'loaded' | 'error', message?: string): void {
  post({ type: 'status', state, ...(message ? { message: message.slice(0, 200) } : {}) });
}

export interface Handlers {
  onInit(init: Init): void;
  onTheme(theme: Theme): void;
  /** A PNG data URL of the current view, or null when there is none. */
  onSnapshot(): string | null;
  /** Protocol 2: a bound param changed (another widget or the document set it). */
  onParam?(name: string, value: ParamValue): void;
  /**
   * Protocol 2: another widget set a bound selection. The value has the
   * shape `init` gave the selection's kind; check it against your own data.
   */
  onSelection?(name: string, value: SelectionValue): void;
  /**
   * The page's answer about this widget's video player: `open`, `closed`
   * (the page removed it), or `refused` (a provider the runtime does not
   * declare or this page does not allow, or an id it does not issue).
   */
  onPlayer?(state: PlayerState): void;
}

export type PlayerState = 'open' | 'closed' | 'refused';

/** A box in the widget's own CSS pixels: left, top, width, height. */
export type Rect = [number, number, number, number];

/**
 * Asks the page to frame a provider's player over this widget at `rect`,
 * playing `video`. The runtime declares the provider under
 * `capabilities.players`; a widget frame has no origin, so the player
 * cannot run inside it. One player per widget: opening another replaces it.
 */
export function openPlayer(provider: 'youtube' | 'vimeo', video: string, rect: Rect): void {
  post({ type: 'player-open', provider, video, rect });
}

/** Places this widget's player at `rect` again. */
export function movePlayer(rect: Rect): void {
  post({ type: 'player-move', rect });
}

/** Removes this widget's player. */
export function closePlayer(): void {
  post({ type: 'player-close' });
}

/**
 * Protocol 2: sets a param this widget owns (`writable` in its `init`).
 * The host checks ownership and the param's rules, and drops the change
 * otherwise; it does not echo an accepted change back.
 */
export function setParam(name: string, value: ParamValue): void {
  post({ type: 'param-set', name, value });
}

/**
 * Protocol 2: sets a document selection this widget binds, for every other
 * widget that binds it; null clears it. Any widget that binds a selection
 * may set it. The host checks the value against the selection's kind and
 * drops it otherwise; it does not echo the change back.
 */
export function select(name: string, value: SelectionValue): void {
  post({ type: 'select', name, value });
}

/** Installs the one message listener and announces `ready`. */
export function startBridge(h: Handlers): void {
  window.addEventListener('message', (e: MessageEvent) => {
    if (e.source !== window.parent) return;
    const d: unknown = e.data;
    if (!isObject(d) || d.mfw !== 1) return;
    try {
      if (d.type === 'init') {
        const init = parseInit(d);
        if (init) h.onInit(init);
        else status('error', 'the host sent a malformed init message');
      } else if (d.type === 'theme') {
        const theme = parseTheme(d);
        if (theme) h.onTheme(theme);
      } else if (d.type === 'param' && typeof d.name === 'string' && paramValueOk(d.value)) {
        h.onParam?.(d.name, d.value);
      } else if (
        d.type === 'selection' &&
        typeof d.name === 'string' &&
        (selectionValueOk('keys', d.value) || selectionValueOk('interval', d.value))
      ) {
        h.onSelection?.(d.name, d.value as SelectionValue);
      } else if (
        d.type === 'player' &&
        (d.state === 'open' || d.state === 'closed' || d.state === 'refused')
      ) {
        h.onPlayer?.(d.state);
      } else if (d.type === 'snapshot-request' && typeof d.requestId === 'string') {
        const png = h.onSnapshot();
        if (png && png.length < 8 * 1024 * 1024) {
          post({ type: 'snapshot', requestId: d.requestId, png });
        }
      }
    } catch (err) {
      status('error', err instanceof Error ? err.message : 'the widget failed');
    }
  });
  post({ type: 'ready', protocols: [...PROTOCOLS] });
}
