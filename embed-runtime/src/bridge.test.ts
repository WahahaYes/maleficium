import { describe, expect, it } from 'vitest';
import {
  MAX_KEYS,
  cleanTokens,
  parseInit,
  parseParams,
  parseSelections,
  parseTheme,
  selectionValueOk,
  tokenValueOk,
} from './bridge';

const theme = { mode: 'dark', tokens: { '--m-color-text': '#fff', color: 'red', '--m-x': 3 } };
const good = {
  type: 'init',
  protocol: 1,
  widgetId: 'tab-results',
  runtime: 'table@1',
  alt: 'Scores',
  options: { sort: 'score' },
  sources: {
    data: { name: 'results.csv', mime: 'text/csv', sha256: 'ab', bytes: new ArrayBuffer(2) },
  },
  theme,
};

describe('bridge parsing', () => {
  it('keeps only --m-* string tokens', () => {
    expect(cleanTokens(theme.tokens)).toEqual({ '--m-color-text': '#fff' });
    expect(cleanTokens(null)).toEqual({});
  });
  it('keeps the allowed value forms', () => {
    for (const v of [
      '#fff',
      '#1E1B24',
      '#1e1b2480',
      'rgb(1, 2, 3)',
      'rgba(1,2,3,0.5)',
      'hsl(210 50% 40%)',
      '"Libertinus Serif", Georgia, serif',
      '1.0625rem',
      'min(100%, 64rem)',
      '1.2',
      '0 2px 8px rgba(30, 27, 36, 0.16)',
    ]) {
      expect(tokenValueOk(v), v).toBe(true);
    }
  });
  it('drops hostile values', () => {
    const hostile = [
      'url(https://example.org/x)',
      'url(#x)',
      'expression(alert(1))',
      '#fff;}body{display:none',
      '#fff}',
      "'Libertinus'",
      '"a";x:y',
      '"</style><script>alert(1)</script>"',
      '</style>',
      '#fff\n.x{}',
      '1rem\n',
      'rgb(1,2,url(x))',
      'var(--m-color-bg)',
      'calc(1px + 1px)',
      '/* */',
      '@import',
      '',
      '1'.repeat(201),
    ];
    for (const v of hostile) expect(tokenValueOk(v), v).toBe(false);
    const tokens = Object.fromEntries(hostile.map((v, i) => [`--m-x-${i}`, v]));
    expect(cleanTokens({ ...tokens, '--m-ok': '#000' })).toEqual({ '--m-ok': '#000' });
    const many = Object.fromEntries(Array.from({ length: 200 }, (_, i) => [`--m-t-${i}`, '#000']));
    expect(Object.keys(cleanTokens(many)).length).toBe(128);
  });
  it('accepts a well-formed init', () => {
    const i = parseInit(good);
    expect(i?.widgetId).toBe('tab-results');
    expect(i?.sources.data.bytes.byteLength).toBe(2);
    expect(i?.theme.tokens).toEqual({ '--m-color-text': '#fff' });
  });
  it('rejects wrong protocol, missing bytes and a bad theme', () => {
    expect(parseInit({ ...good, protocol: 3 })).toBeNull();
    expect(parseInit({ ...good, sources: { data: { name: 'x', bytes: 'text' } } })).toBeNull();
    expect(parseInit({ ...good, theme: { mode: 'sepia', tokens: {} } })).toBeNull();
    expect(parseInit({ ...good, sources: null })).toBeNull();
    expect(parseInit('init')).toBeNull();
    expect(parseTheme({ mode: 'light' })).toEqual({ mode: 'light', tokens: {} });
  });
});

describe('protocol 2 params', () => {
  const params = {
    gain: { value: 2, writable: true, type: 'number', minimum: 0, maximum: 9, step: 0.5 },
    mode: { value: 'a', writable: false, type: 'string', enum: ['a', 'b'] },
  };
  it('reads params in protocol 2 and none in protocol 1', () => {
    const two = parseInit({ ...good, protocol: 2, params });
    expect(two?.protocol).toBe(2);
    expect(two?.params).toEqual(params);
    const one = parseInit({ ...good, params });
    expect(one?.protocol).toBe(1);
    expect(one?.params).toEqual({});
    expect(parseInit({ ...good, protocol: 3 })).toBeNull();
  });
  it('drops malformed params and keeps the rest', () => {
    const got = parseParams({
      ok: { value: true, type: 'boolean' },
      'bad name': { value: 1, type: 'number' },
      noType: { value: 1 },
      inf: { value: Infinity, type: 'number' },
      obj: { value: { x: 1 }, type: 'string' },
      long: { value: 'x'.repeat(201), type: 'string' },
      odd: { value: 1, type: 'number', minimum: 'no', enum: [1] },
    });
    expect(got).toEqual({
      ok: { value: true, writable: false, type: 'boolean' },
      odd: { value: 1, writable: false, type: 'number' },
    });
    expect(parseParams(null)).toEqual({});
  });
});

describe('protocol 2 selections', () => {
  const selections = {
    pick: { kind: 'keys', value: ['a', 2] },
    span: { kind: 'interval', value: [0.5, 3] },
    none: { kind: 'interval', value: null },
  };
  it('reads selections in protocol 2 and none in protocol 1', () => {
    expect(parseInit({ ...good, protocol: 2, selections })?.selections).toEqual(selections);
    expect(parseInit({ ...good, selections })?.selections).toEqual({});
    expect(parseInit({ ...good, protocol: 2 })?.selections).toEqual({});
  });
  it('checks a value against its kind', () => {
    expect(selectionValueOk('keys', [])).toBe(true);
    expect(selectionValueOk('keys', ['x', 1, -2.5])).toBe(true);
    expect(selectionValueOk('keys', [NaN])).toBe(false);
    expect(selectionValueOk('keys', [{ id: 1 }])).toBe(false);
    expect(selectionValueOk('keys', ['x'.repeat(201)])).toBe(false);
    expect(selectionValueOk('keys', new Array(MAX_KEYS + 1).fill(1))).toBe(false);
    expect(selectionValueOk('interval', [1, 1])).toBe(true);
    expect(selectionValueOk('interval', [2, 1])).toBe(false);
    expect(selectionValueOk('interval', [1, Infinity])).toBe(false);
    expect(selectionValueOk('interval', [1, 2, 3])).toBe(false);
    expect(selectionValueOk('interval', ['1', '2'])).toBe(false);
    expect(selectionValueOk('keys', null)).toBe(true);
    expect(selectionValueOk('keys', 'a')).toBe(false);
  });
  it('drops malformed selections and keeps the rest', () => {
    expect(
      parseSelections({
        ok: { kind: 'keys', value: null },
        brush: { kind: 'range', value: null },
        span: { kind: 'interval', value: [3, 1] },
        Bad: { kind: 'keys', value: [] },
        bare: 'keys',
      }),
    ).toEqual({ ok: { kind: 'keys', value: null } });
    expect(parseSelections([])).toEqual({});
  });
});
