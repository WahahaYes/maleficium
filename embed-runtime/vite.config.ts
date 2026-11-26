// Builds one built-in widget runtime into a package under
// embed-runtime/built/<name>/: its index.html and one readable classic script
// per part (buildRuntimePackage), which the app embeds and folds like any
// package, and a runtime may extend. Offline by construction: everything is
// bundled from node_modules or comes from the kit, nothing is fetched. The output is committed;
// rerun `npm run build:runtimes` after editing one (embed-runtime/src/
// fresh.test.ts fails on a stale build).
import { defineConfig } from 'vite';
import { viteSingleFile } from 'vite-plugin-singlefile';
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import process from 'node:process';
import { build } from 'vite';
import type { Plugin } from 'vite';

/** Every runtime: each directory under embed-runtime/src/ with a runtime.json. */
export const RUNTIMES = readdirSync('embed-runtime/src')
  .filter((d) => existsSync(`embed-runtime/src/${d}/runtime.json`))
  .sort();

/** What a fork's viewer reads from the page's other scripts: three.js
 *  and its addons from `THREE`, the bridge from `mfwBridge`. */
const isBridge = (id: string) => /[\\/]bridge(\.ts)?$/.test(id);
const forkGlobal = (id: string) =>
  isBridge(id) ? 'mfwBridge' : id === 'three' || id.startsWith('three/') ? 'THREE' : null;

/** three.js's licence beside the vendored script (the fork's `licenseFile`). */
function threeLicense(): Plugin {
  return {
    name: 'three-license',
    generateBundle() {
      this.emitFile({
        type: 'asset',
        fileName: 'LICENSE',
        source: readFileSync('node_modules/three/LICENSE', 'utf8'),
      });
    },
  };
}

/** Where the kit modules' sources live. */
const KIT_SRC = 'embed-runtime/src/kit';

/** The kit modules under `dir`: `<name>.ts` or `<name>/index.ts`, by name. */
export function kitSources(dir: string): Map<string, string> {
  const found = new Map<string, string>();
  if (!existsSync(dir)) return found;
  for (const e of readdirSync(dir, { withFileTypes: true }).sort((a, b) =>
    a.name < b.name ? -1 : 1,
  )) {
    if (e.isDirectory() && existsSync(resolve(dir, e.name, 'index.ts'))) {
      found.set(e.name, resolve(dir, e.name, 'index.ts'));
    } else if (e.isFile() && /^[a-z][a-z0-9-]*\.ts$/.test(e.name) && !e.name.endsWith('.test.ts')) {
      found.set(e.name.slice(0, -3), resolve(dir, e.name));
    }
  }
  return found;
}

const KIT_EXTERNAL = 'mkit:';

/** An import of another kit module stays external: it is `mkit.<name>` at run time. */
function kitExternals(self: string, sources: Map<string, string>): Plugin {
  const entries = new Map([...sources].map(([n, f]) => [f, n]));
  return {
    name: 'kit-externals',
    enforce: 'pre',
    resolveId(source, importer) {
      if (!importer || !source.startsWith('.')) return null;
      const base = resolve(dirname(importer), source);
      for (const c of [base, `${base}.ts`, `${base}/index.ts`]) {
        const n = entries.get(c);
        if (n !== undefined && n !== self) return { id: KIT_EXTERNAL + n, external: true };
      }
      return null;
    },
  };
}

/** Every module under `dir` built as one classic script assigning
 *  `globalThis.mkit.<name>`, as `<name>.js`, with `modules.json`: each
 *  module's `deps` (the kit modules it imports) and `bytes`. */
export async function buildKitModules(dir: string): Promise<Map<string, string>> {
  const sources = kitSources(dir);
  const out = new Map<string, string>();
  const index: Record<string, { deps: string[]; bytes: number }> = {};
  for (const [name, entry] of sources) {
    const result = await build({
      configFile: false,
      logLevel: 'silent',
      plugins: [kitExternals(name, sources)],
      // Some vendored code (plotly.js) names Node's `global`.
      define: { global: 'globalThis' },
      build: {
        write: false,
        target: 'es2020',
        lib: { entry, formats: ['iife'], name: `mkit.${name}`, fileName: () => `${name}.js` },
        rollupOptions: {
          external: (id: string) => id.startsWith(KIT_EXTERNAL),
          output: {
            globals: (id: string) =>
              id.startsWith(KIT_EXTERNAL) ? `mkit.${id.slice(KIT_EXTERNAL.length)}` : id,
          },
        },
      },
    });
    const outputs = (Array.isArray(result) ? result : [result as { output: unknown[] }]).flatMap(
      (r) => (r as { output: { type: string; code?: string; imports?: string[] }[] }).output,
    );
    const chunk = outputs.find((o) => o.type === 'chunk');
    if (!chunk?.code) throw new Error(`kit module ${name}: the build produced no script`);
    out.set(`${name}.js`, chunk.code);
    index[name] = {
      deps: (chunk.imports ?? []).map((i) => i.slice(KIT_EXTERNAL.length)).sort(),
      bytes: Buffer.byteLength(chunk.code),
    };
  }
  out.set('modules.json', JSON.stringify(index, null, 2) + '\n');
  return out;
}

/** A runtime's imports of kit modules stay external (`mkit.<name>`, spliced
 *  in at mount), and each must be listed in its `runtime.json` `kit.modules`. */
function runtimeKit(runtime: string): Plugin {
  const sources = kitSources(KIT_SRC);
  const ext = kitExternals('', sources);
  const used = new Set<string>();
  return {
    ...ext,
    name: 'runtime-kit',
    resolveId(source, importer, options) {
      const r = (ext.resolveId as (s: string, i?: string, o?: unknown) => unknown)(
        source,
        importer,
        options,
      ) as { id: string } | null;
      if (r) used.add(r.id.slice(KIT_EXTERNAL.length));
      return r;
    },
    generateBundle() {
      const manifest = JSON.parse(
        readFileSync(`embed-runtime/src/${runtime}/runtime.json`, 'utf8'),
      ) as { kit?: { modules?: string[] } };
      const listed = new Set(manifest.kit?.modules ?? []);
      const missing = [...used].filter((n) => !listed.has(n)).sort();
      if (missing.length)
        throw new Error(
          `${runtime}: imports kit modules its runtime.json does not list: ${missing}`,
        );
    },
  };
}

/** The parts of a built-in: each `<script type="module" src="./<part>.ts">`
 *  in its source index.html, in order. */
const PART = /<script type="module" src="\.\/([a-z][a-z0-9-]*)\.ts"><\/script>/g;

/** A built-in as a package: its index.html with each part built to a
 *  readable classic script `<part>.js` (kit imports stay `mkit.<name>`, and
 *  must be listed in its runtime.json) and the tag pointed at it. Parts run
 *  in order and share only globals, so a runtime extending the built-in can
 *  replace one by path. */
export async function buildRuntimePackage(runtime: string): Promise<Map<string, string>> {
  const dir = `embed-runtime/src/${runtime}`;
  const source = readFileSync(`${dir}/index.html`, 'utf8');
  const parts = [...source.matchAll(PART)].map((m) => m[1]);
  if (!parts.length) throw new Error(`${runtime}: index.html loads no ./<part>.ts script`);
  const out = new Map<string, string>();
  for (const part of parts) {
    const result = await build({
      configFile: false,
      logLevel: 'silent',
      plugins: [runtimeKit(runtime)],
      // Some vendored code (plotly.js) names Node's `global`.
      define: { global: 'globalThis' },
      build: {
        write: false,
        target: 'es2020',
        minify: false,
        lib: { entry: resolve(dir, `${part}.ts`), formats: ['iife'], name: 'mfwPart' },
        rollupOptions: {
          external: (id: string) => id.startsWith(KIT_EXTERNAL),
          output: {
            globals: (id: string) =>
              id.startsWith(KIT_EXTERNAL) ? `mkit.${id.slice(KIT_EXTERNAL.length)}` : id,
          },
        },
      },
    });
    const outputs = (Array.isArray(result) ? result : [result as { output: unknown[] }]).flatMap(
      (r) => (r as { output: { type: string; code?: string }[] }).output,
    );
    const chunk = outputs.find((o) => o.type === 'chunk');
    if (!chunk?.code) throw new Error(`${runtime}: part ${part} built no script`);
    out.set(`${part}.js`, chunk.code);
  }
  out.set(
    'index.html',
    source.replace(PART, (_m, part: string) => `<script src="./${part}.js"></script>`),
  );
  return out;
}

/** Emits [`buildRuntimePackage`]'s files as the build's own output. */
function runtimePackage(runtime: string): Plugin {
  const entry = '\0runtime-entry';
  return {
    name: 'runtime-package',
    resolveId: (id) => (id === 'runtime-entry' ? entry : null),
    load: (id) => (id === entry ? 'export {}' : null),
    async generateBundle(_o, bundle) {
      for (const key of Object.keys(bundle)) delete bundle[key];
      for (const [fileName, source] of await buildRuntimePackage(runtime)) {
        this.emitFile({ type: 'asset', fileName, source });
      }
    },
  };
}

/** Emits [`buildKitModules`]' files as the build's own output. */
function kitBuild(): Plugin {
  const entry = '\0kit-entry';
  return {
    name: 'kit-build',
    resolveId: (id) => (id === 'kit-entry' ? entry : null),
    load: (id) => (id === entry ? 'export {}' : null),
    async generateBundle(_o, bundle) {
      for (const key of Object.keys(bundle)) delete bundle[key];
      for (const [fileName, source] of await buildKitModules(KIT_SRC)) {
        this.emitFile({ type: 'asset', fileName, source });
      }
    },
  };
}

export default defineConfig(({ mode }) => {
  // The kit modules widgets get spliced in at mount: one classic script
  // per module, committed beside the other built runtimes.
  if (mode === 'kit') {
    return {
      plugins: [kitBuild()],
      build: {
        outDir: 'embed-runtime/built/kit',
        emptyOutDir: true,
        target: 'es2020',
        rollupOptions: { input: 'kit-entry' },
      },
    };
  }
  // The bridge authors copy into their own runtimes: bridge.ts as one
  // classic script, committed beside the built-ins the scaffold copies it from.
  if (mode === 'bridge') {
    return {
      build: {
        outDir: 'embed-runtime/built/bridge',
        emptyOutDir: true,
        target: 'es2020',
        lib: {
          entry: 'embed-runtime/src/bridge.ts',
          formats: ['iife'],
          name: 'mfwBridge',
          fileName: () => 'bridge.js',
        },
      },
    };
  }
  // The live-equation formula interpreter the reader page inlines when a
  // paper has live equations: expr.ts as one classic script, committed so
  // the exporter can include it.
  if (mode === 'expr') {
    return {
      build: {
        outDir: 'embed-runtime/built/expr',
        emptyOutDir: true,
        target: 'es2020',
        lib: {
          entry: 'embed-runtime/src/expr.ts',
          formats: ['iife'],
          name: 'mfwExpr',
          fileName: () => 'expr.js',
        },
      },
    };
  }
  // A `model@1` fork (the scaffold's `from: model@1`): three.js as a
  // vendored classic script with its licence, and the viewer as a readable
  // classic script over it and the bridge, both committed for the scaffold.
  if (mode === 'fork-three') {
    return {
      plugins: [threeLicense()],
      build: {
        outDir: 'embed-runtime/built/model-fork/vendor/three',
        emptyOutDir: true,
        target: 'es2020',
        chunkSizeWarningLimit: 4000,
        lib: {
          entry: 'embed-runtime/src/model/three-vendor.ts',
          formats: ['iife'],
          name: 'THREE',
          fileName: () => 'three.js',
        },
      },
    };
  }
  if (mode === 'fork-viewer') {
    return {
      build: {
        outDir: 'embed-runtime/built/model-fork',
        emptyOutDir: false,
        target: 'es2020',
        minify: false,
        lib: {
          entry: 'embed-runtime/src/model/viewer.ts',
          formats: ['iife'],
          name: 'mfwModelViewer',
          fileName: () => 'viewer.js',
        },
        rollupOptions: {
          external: (id: string) => forkGlobal(id) !== null,
          output: { globals: (id: string) => forkGlobal(id) ?? id },
        },
      },
    };
  }
  if (RUNTIMES.includes(process.env.RUNTIME ?? mode)) {
    const runtime = process.env.RUNTIME ?? mode;
    return {
      plugins: [runtimePackage(runtime)],
      build: {
        outDir: `embed-runtime/built/${runtime}`,
        emptyOutDir: true,
        target: 'es2020',
        rollupOptions: { input: 'runtime-entry' },
      },
    };
  }
  // liveeq has no runtime.json: the reader mounts it for mode=widget
  // equations, and no author places it as a widget. It stays one file.
  return {
    root: 'embed-runtime/src/liveeq',
    plugins: [viteSingleFile()],
    build: {
      outDir: '../../built/liveeq',
      emptyOutDir: true,
      target: 'es2020',
      rollupOptions: { input: 'embed-runtime/src/liveeq/index.html' },
    },
  };
});
