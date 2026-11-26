// The runtimes ship from committed builds. This fails when a runtime's source
// changed without `npm run build:runtimes`.
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { createContext, runInContext } from 'node:vm';
import { build } from 'vite';
import { describe, expect, it } from 'vitest';
import { RUNTIMES, buildKitModules, buildRuntimePackage } from '../vite.config';

type Output = { output: { fileName: string; source?: string; code?: string }[] };

/** Every file under `dir`, by `/`-separated path below it. */
function filesUnder(dir: string, prefix = ''): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) =>
    e.isDirectory() ? filesUnder(join(dir, e.name), `${prefix}${e.name}/`) : [`${prefix}${e.name}`],
  );
}

describe('committed widget runtimes', () => {
  // A built-in is a package: every committed file, and no other, is a fresh
  // build's (index.html, its parts, its samples).
  it.each(RUNTIMES)(
    'the %s package matches a fresh build of its source',
    async (name) => {
      const fresh = await buildRuntimePackage(name);
      const dir = `embed-runtime/built/${name}`;
      expect(filesUnder(dir).sort(), 'run npm run build:runtimes').toEqual(
        [...fresh.keys()].sort(),
      );
      for (const [file, bytes] of fresh) {
        expect(
          readFileSync(join(dir, file)).equals(Buffer.from(bytes)),
          `${name}/${file}: run npm run build:runtimes and commit the result`,
        ).toBe(true);
      }
    },
    60_000,
  );

  // liveeq has no runtime.json (the reader mounts it): it ships as one file.
  it.each(['liveeq'])(
    '%s/index.html matches a fresh build of its source',
    async (name) => {
      const out = (await build({
        configFile: 'embed-runtime/vite.config.ts',
        mode: name,
        logLevel: 'silent',
        build: { write: false },
      })) as unknown as Output[] | Output;
      const outputs = Array.isArray(out) ? out.flatMap((o) => o.output) : out.output;
      const html = outputs.find((o) => o.fileName.endsWith('index.html'));
      expect(html, `the build produced index.html for ${name}`).toBeDefined();
      const committed = readFileSync(`embed-runtime/built/${name}/index.html`, 'utf8');
      expect(
        committed === (html!.source ?? html!.code),
        'run npm run build:runtimes and commit the result',
      ).toBe(true);
    },
    60_000,
  );

  // The bridge ships as a classic script authors copy into their own
  // runtimes; like the built-ins it is committed and goes stale loudly.
  it('bridge/bridge.js matches a fresh build of bridge.ts', async () => {
    const out = (await build({
      configFile: 'embed-runtime/vite.config.ts',
      mode: 'bridge',
      logLevel: 'silent',
      build: { write: false },
    })) as unknown as Output[] | Output;
    const outputs = Array.isArray(out) ? out.flatMap((o) => o.output) : out.output;
    const js = outputs.find((o) => o.fileName === 'bridge.js');
    expect(js, 'the build produced bridge.js').toBeDefined();
    const committed = readFileSync('embed-runtime/built/bridge/bridge.js', 'utf8');
    expect(
      committed === (js!.source ?? js!.code),
      'run npm run build:runtimes and commit the result',
    ).toBe(true);
  }, 60_000);

  // Committed outputs that are not widget runtimes, each against a fresh
  // build of its mode.
  it.each([
    // The formula interpreter the reader inlines for live equations.
    ['expr', 'expr.js', 'expr/expr.js'],
  ])(
    '%s: %s matches a fresh build',
    async (mode, file, path) => {
      const out = (await build({
        configFile: 'embed-runtime/vite.config.ts',
        mode,
        logLevel: 'silent',
        build: { write: false },
      })) as unknown as Output[] | Output;
      const outputs = Array.isArray(out) ? out.flatMap((o) => o.output) : out.output;
      const built = outputs.find((o) => o.fileName === file);
      expect(built, `the build produced ${file}`).toBeDefined();
      const committed = readFileSync(`embed-runtime/built/${path}`, 'utf8');
      expect(
        committed === (built!.source ?? built!.code),
        'run npm run build:runtimes and commit the result',
      ).toBe(true);
    },
    60_000,
  );

  // The kit modules widgets get spliced in: every file of the committed
  // kit build is a fresh build of embed-runtime/src/kit, and nothing else
  // sits there.
  it('kit: built/kit matches a fresh build of src/kit', async () => {
    const fresh = await buildKitModules('embed-runtime/src/kit');
    const committed = readdirSync('embed-runtime/built/kit').sort();
    expect(committed, 'run npm run build:kit and commit the result').toEqual(
      [...fresh.keys()].sort(),
    );
    for (const [file, source] of fresh) {
      expect(
        readFileSync(`embed-runtime/built/kit/${file}`, 'utf8') === source,
        `${file}: run npm run build:kit and commit the result`,
      ).toBe(true);
    }
  }, 60_000);

  // Kit modules as classic scripts: each assigns `globalThis.mkit.<name>`,
  // an import of a sibling module reads `mkit.<dep>`, and modules.json
  // records each one's deps and bytes. Sources here are synthetic.
  it('kit: a module is a classic script over its siblings, listed in modules.json', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'kit-'));
    mkdirSync(join(dir, 'axes'));
    writeFileSync(join(dir, 'scales.ts'), 'export const scale = (x: number) => x * 2;');
    writeFileSync(
      join(dir, 'axes', 'index.ts'),
      "import { tick } from './ticks';\nimport { scale } from '../scales';\nexport const axis = (x: number) => tick(scale(x));",
    );
    writeFileSync(
      join(dir, 'axes', 'ticks.ts'),
      'export const tick = (x: number) => Math.round(x);',
    );
    writeFileSync(
      join(dir, 'legend.ts'),
      "import { axis } from './axes';\nimport { scale } from './scales';\nexport const legend = () => axis(scale(1));",
    );
    writeFileSync(join(dir, 'legend.test.ts'), 'throw new Error("tests are not modules");');
    const built = await buildKitModules(dir);
    expect([...built.keys()].sort()).toEqual(['axes.js', 'legend.js', 'modules.json', 'scales.js']);
    const index = JSON.parse(built.get('modules.json')!) as Record<
      string,
      { deps: string[]; bytes: number }
    >;
    expect(Object.keys(index)).toEqual(['axes', 'legend', 'scales']);
    expect(index.scales.deps).toEqual([]);
    expect(index.axes.deps).toEqual(['scales']);
    expect(index.legend.deps).toEqual(['axes', 'scales']);
    for (const [name, { bytes }] of Object.entries(index)) {
      expect(bytes).toBe(Buffer.byteLength(built.get(`${name}.js`)!));
    }
    // Run in dependency order as classic scripts of one realm, as the
    // reader splices them.
    const realm = createContext({});
    for (const name of ['scales', 'axes', 'legend']) {
      runInContext(built.get(`${name}.js`)!, realm);
    }
    expect(runInContext('mkit.legend.legend()', realm)).toBe(4);
    expect(built.get('axes.js')).not.toContain('./ticks');
    expect(built.get('axes.js')).not.toContain('../scales');
  }, 60_000);
});
