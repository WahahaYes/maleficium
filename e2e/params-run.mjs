// Document params over bridge protocol 2, in each browser. Builds a
// single-file reader page around the real embed-runtime/reader/reader.js
// with four sandboxed widgets that speak the bridge by hand: `owner` owns
// the param `gain` (local `k`), `binder` and `late` bind it (local `g`),
// and `old` binds it but speaks protocol 1. Asserts protocol 2 frames get
// the param in init (writable only for the owner), protocol 1 frames get
// protocol 1 and no param messages, an owner's change reaches every other
// binder under its local name and not the owner, a widget mounted later
// gets the current value in init, and each refused write (non-owner, a
// value outside the rules, an unbound name) is dropped with a warning.
// Selections ride the same frames: `owner`, `binder`, `old` and `late` bind
// the interval `span` (no owner: any binder sets it), `binder` alone binds
// the keys selection `pick`. Asserts init carries each bound selection's
// kind and current value, a set reaches every other protocol 2 binder under
// its local name (never the setter), null clears, a late widget starts at
// the current value, and a value not of the kind or an unbound name is
// dropped with a warning. `page` is author html (b92.10): it reads `gain`
// read-only, and its write is refused.
//
//   node e2e/params-run.mjs [--browser chromium|firefox|webkit]   (default: all three)
import { chromium, firefox, webkit } from 'playwright-core';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

const engines = { chromium, firefox, webkit };
const i = process.argv.indexOf('--browser');
const names = i < 0 ? Object.keys(engines) : [process.argv[i + 1]];
if (!names.every((n) => engines[n])) {
  console.error('usage: node e2e/params-run.mjs [--browser chromium|firefox|webkit]');
  process.exit(2);
}

let failed = 0;
const check = (name, ok, detail = '') => {
  console.log(`${ok ? 'ok' : 'FAIL'}: ${name}${ok ? '' : ` -- ${detail}`}`);
  if (!ok) failed++;
};

// A widget document: records its init and the param messages it hears, and
// (the owner) tries one good write and three refused ones.
const widgetDoc = (role, proto2) => `<!doctype html><meta charset="utf-8"><script>
window.__role = ${JSON.stringify(role)}; window.__got = []; window.__sel = []; window.__init = null;
function post(m) { m.mfw = 1; parent.postMessage(m, '*'); }
window.__set = function (name, value) { post({ type: 'param-set', name: name, value: value }); };
window.__select = function (name, value) { post({ type: 'select', name: name, value: value }); };
addEventListener('message', function (e) {
  var d = e.data;
  if (e.source !== parent || !d || d.mfw !== 1) return;
  if (d.type === 'init') {
    window.__init = {
      protocol: d.protocol,
      params: d.params === undefined ? null : d.params,
      selections: d.selections === undefined ? null : d.selections,
    };
    post({ type: 'status', state: 'loaded' });
    if (__role === 'owner') {
      __set('k', 4); __set('k', 99); __set('k', 'x'); __set('nope', 1);
      __select('s', [3, 1]); __select('s', ['a', 'b']); __select('zz', null); __select('s', [1, 3]);
    }
    if (__role === 'binder') __set('g', 7);
    if (__role === 'page') __set('level', 2);
  } else if (d.type === 'param') window.__got.push([d.name, d.value]);
  else if (d.type === 'selection') window.__sel.push([d.name, d.value]);
});
post(${proto2} ? { type: 'ready', protocols: [1, 2] } : { type: 'ready' });
</script><p>${role}</p>`;

const widgets = [
  { id: 'owner', proto2: true, binds: { k: 'gain' }, picks: { s: 'span' } },
  { id: 'binder', proto2: true, binds: { g: 'gain' }, picks: { b: 'span', p: 'pick' } },
  { id: 'old', proto2: false, binds: { g: 'gain' }, picks: { b: 'span' } },
  { id: 'page', proto2: true, html: true, binds: { level: 'gain' } },
  { id: 'late', proto2: true, binds: { g: 'gain' }, picks: { b: 'span' } },
];
const manifest = {
  runtimes: { 'probe@1': {} },
  assets: {},
  params: {
    gain: { type: 'number', default: 1, minimum: 0, maximum: 10, step: 0.5, owner: 'owner' },
  },
  selections: { span: { kind: 'interval' }, pick: { kind: 'keys' } },
  widgets: widgets.map((w) =>
    w.html
      ? { id: w.id, type: 'html', params: w.binds }
      : {
          id: w.id,
          type: 'custom',
          runtime: 'probe@1',
          sources: {},
          params: w.binds,
          ...(w.picks ? { selections: w.picks } : {}),
        },
  ),
};
const docs = Object.fromEntries(widgets.map((w) => [w.id, widgetDoc(w.id, w.proto2)]));
const figure = (id) =>
  `<figure data-widget="${id}"><div class="frame" style="height:120px"></div><img alt="${id}"></figure>`;
const json = (v) => JSON.stringify(v).replace(/</g, '\\u003c');
const reader = readFileSync(
  new URL('../embed-runtime/reader/reader.js', import.meta.url),
  'utf8',
).replace('__FOLDER__', 'false');
const page = `<!doctype html><html lang="en"><head><meta charset="utf-8"><title>params</title></head>
<body class="m-reader"><main>${figure('owner')}${figure('binder')}${figure('old')}${figure('page')}
<div style="height:4000px"></div>${figure('late')}</main>
<script type="application/json" id="mfw-manifest">${json(manifest)}</script>
<script type="application/json" id="mfw-widgets">${json(docs)}</script>
<script type="application/json" id="mfw-theme">${json({ light: {}, dark: {} })}</script>
<script>${reader}</script></body></html>`;

const dir = mkdtempSync(join(tmpdir(), 'maleficium-params-'));
const file = join(dir, 'index.html');
writeFileSync(file, page);

async function until(fn, ms = 20_000) {
  const end = Date.now() + ms;
  for (;;) {
    const v = await fn();
    if (v || Date.now() > end) return v;
    await new Promise((r) => setTimeout(r, 100));
  }
}

for (const name of names) {
  const browser = await engines[name].launch({ headless: true });
  const tab = await browser.newPage();
  const warnings = [];
  tab.on('console', (m) => {
    if (m.type() === 'warning' && m.text().startsWith('maleficium:')) warnings.push(m.text());
  });
  await tab.goto(pathToFileURL(file).href);
  // Each widget's frame, found by the role its document records.
  const frameOf = async (role) => {
    for (const f of tab.frames()) {
      try {
        if ((await f.evaluate(() => window.__role)) === role) return f;
      } catch {
        /* a frame still loading, or the wrapper */
      }
    }
    return null;
  };
  const state = async (role) => {
    const f = await frameOf(role);
    return f
      ? f.evaluate(() => ({ init: window.__init, got: window.__got, sel: window.__sel }))
      : null;
  };
  const at = (s) => `[${name}] ${s}`;

  const ready = await until(async () => {
    const all = await Promise.all(['owner', 'binder', 'old', 'page'].map(state));
    return all.every((s) => s && s.init) ? all : null;
  });
  check(at('the four widgets in view start'), !!ready, JSON.stringify(ready));
  const [owner, binder, old, page] = ready ?? [{}, {}, {}, {}];
  check(
    at('the owner gets its param in init, writable'),
    owner.init?.protocol === 2 &&
      owner.init.params?.k?.writable === true &&
      owner.init.params.k.maximum === 10,
    JSON.stringify(owner.init),
  );
  check(
    at('a binder gets it read-only under its local name'),
    binder.init?.protocol === 2 &&
      binder.init.params?.g?.writable === false &&
      !('k' in binder.init.params),
    JSON.stringify(binder.init),
  );
  check(
    at('a protocol 1 widget gets protocol 1 and no params or selections'),
    old.init?.protocol === 1 && old.init.params === null && old.init.selections === null,
    JSON.stringify(old.init),
  );
  // The owner sets `span` to [1, 3] once its own init arrives, so a binder
  // mounted after that set starts at [1, 3] instead of null.
  const binderSpan = (v) =>
    `{"b":{"kind":"interval","value":${v}},"p":{"kind":"keys","value":null}}`;
  check(
    at('init carries each bound selection, kind and value, under its local name'),
    JSON.stringify(owner.init?.selections) === '{"s":{"kind":"interval","value":null}}' &&
      [binderSpan('null'), binderSpan('[1,3]')].includes(JSON.stringify(binder.init?.selections)),
    JSON.stringify([owner.init?.selections, binder.init?.selections]),
  );
  check(
    at('author html reads its bound param read-only'),
    page.init?.protocol === 2 &&
      page.init.params?.level?.writable === false &&
      JSON.stringify(page.init.selections) === '{}',
    JSON.stringify(page.init),
  );

  // The owner's first write (4) reaches the binder by init or by message.
  const seen = (s) => (s.got.length ? s.got[s.got.length - 1][1] : s.init.params.g.value);
  check(
    at("the binder follows the owner's write"),
    (await until(async () => seen(await state('binder')) === 4)) === true,
  );

  const of = await frameOf('owner');
  await of.evaluate(() => window.__set('k', 6.5));
  const b = await until(async () => {
    const s = await state('binder');
    return s.got.some(([n, v]) => n === 'g' && v === 6.5) ? s : null;
  });
  check(
    at('a later change reaches the binder under its local name'),
    !!b,
    JSON.stringify(await state('binder')),
  );
  const o = await state('owner');
  check(at('the owner hears no echo of its own change'), o.got.length === 0, JSON.stringify(o.got));
  check(at('a protocol 1 widget hears no param message'), (await state('old')).got.length === 0);

  // Selections: the owner's one good set ([1, 3]) reaches the binder by
  // init or message, then the binder's own sets reach the owner.
  const spanOf = (s, local) =>
    s.sel
      .filter(([n]) => n === local)
      .map(([, v]) => JSON.stringify(v))
      .pop() ?? JSON.stringify(s.init.selections[local].value);
  check(
    at("a binder follows another binder's selection"),
    (await until(async () => spanOf(await state('binder'), 'b') === '[1,3]')) === true,
    JSON.stringify(await state('binder')),
  );
  const bf = await frameOf('binder');
  await bf.evaluate(() => window.__select('b', [2, 5]));
  check(
    at('any binder may set it, and the others hear it under their own name'),
    (await until(async () => spanOf(await state('owner'), 's') === '[2,5]')) === true,
    JSON.stringify(await state('owner')),
  );
  check(
    at('a setter hears no echo of its own selection'),
    !(await state('binder')).sel.some(([, v]) => JSON.stringify(v) === '[2,5]') &&
      !(await state('owner')).sel.some(([, v]) => JSON.stringify(v) === '[1,3]'),
    JSON.stringify([(await state('owner')).sel, (await state('binder')).sel]),
  );
  check(
    at('a protocol 1 widget hears no selection message'),
    (await state('old')).sel.length === 0,
  );
  check(
    at('a selection nobody else binds reaches nobody'),
    (await bf.evaluate(() => window.__select('p', ['x', 2]))) === undefined &&
      !(await state('owner')).sel.some(([n]) => n === 'p'),
  );

  await tab.evaluate(() => document.querySelector('figure[data-widget="late"]').scrollIntoView());
  const late = await until(async () => (await state('late'))?.init);
  check(
    at('a widget mounted later starts at the current value'),
    late?.params?.g?.value === 6.5 && JSON.stringify(late?.selections?.b?.value) === '[2,5]',
    JSON.stringify(late),
  );
  await bf.evaluate(() => window.__select('b', null));
  check(
    at('null clears the selection for every binder'),
    (await until(async () => {
      const [o, l] = await Promise.all([state('owner'), state('late')]);
      return spanOf(o, 's') === 'null' && spanOf(l, 'b') === 'null';
    })) === true,
  );

  await until(async () => warnings.length >= 8, 5_000);
  const has = (s) => warnings.some((w) => w.includes(s));
  check(
    at('refused writes are dropped and logged'),
    warnings.length === 8 &&
      has('widget binder cannot set param g: it belongs to owner') &&
      has('widget page cannot set param level: it belongs to owner') &&
      has('widget owner cannot set selection zz: it binds no such selection') &&
      warnings.filter((w) =>
        w.includes('owner cannot set selection s: the value is not a [low, high] range'),
      ).length === 2 &&
      has('widget owner cannot set param nope: it binds no such param') &&
      warnings.filter((w) => w.includes('owner cannot set param k: the value breaks its rules'))
        .length === 2,
    JSON.stringify(warnings),
  );
  check(
    at('no refused value reached a binder'),
    !(await state('binder')).got.some(([, v]) => v === 99 || v === 'x' || v === 7),
  );
  await browser.close();
}
rmSync(dir, { recursive: true, force: true });
console.log(failed ? `${failed} check(s) failed` : 'all params checks passed');
process.exit(failed ? 1 : 0);
