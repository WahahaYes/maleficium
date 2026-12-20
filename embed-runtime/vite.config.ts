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

/** The folder of the npm package a bundled module id belongs to, if any. */
function packageDir(id: string): string | null {
  const at = id.lastIndexOf('/node_modules/');
  if (at < 0) return null;
  const rest = id.slice(at + '/node_modules/'.length).split('/');
  const depth = rest[0].startsWith('@') ? 2 : 1;
  return id.slice(0, at) + '/node_modules/' + rest.slice(0, depth).join('/');
}

/** The standard MIT licence text, for a package that names MIT but ships
 *  no licence text of its own. */
const MIT = `Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.`;

type Package = {
  name: string;
  version: string;
  license?: string;
  author?: string | { name?: string };
};

/** A text file of `dir` whose name matches `name`, with LF line endings. */
function textFile(dir: string, name: RegExp): string | null {
  const file = readdirSync(dir)
    .filter((f) => name.test(f))
    .sort()[0];
  return file ? readFileSync(`${dir}/${file}`, 'utf8').replace(/\r\n?/g, '\n').trim() : null;
}

/** The licence section of a README when it holds a licence text (a
 *  copyright line or a grant), not only a pointer to one. */
function readmeLicence(readme: string): string | null {
  const lines = readme.split('\n');
  const at = lines.findIndex((l) => /^#{1,6}\s*licen[cs]e\b/i.test(l));
  if (at < 0) return null;
  const level = lines[at].match(/^#+/)?.[0].length ?? 1;
  const end = lines.findIndex(
    (l, i) => i > at && /^#+\s/.test(l) && (l.match(/^#+/)?.[0].length ?? 9) <= level,
  );
  const section = lines
    .slice(at + 1, end < 0 ? undefined : end)
    .join('\n')
    .trim();
  return /copyright|permission is hereby granted/i.test(section) ? section : null;
}

/** A package's licence text: its licence file, else its README's licence
 *  section, else for MIT the standard text under its author's name. */
function licenceText(dir: string, pkg: Package): string {
  const file = textFile(dir, /^licen[cs]e(\.(md|txt))?$/i);
  if (file) return file;
  const readme = textFile(dir, /^readme(\.md)?$/i);
  const section = readme ? readmeLicence(readme) : null;
  if (section) return section;
  if (pkg.license !== 'MIT') return '';
  const author = typeof pkg.author === 'string' ? pkg.author.split(' <')[0] : pkg.author?.name;
  return `Copyright (c) ${author ?? `the ${pkg.name} authors`}\n\n${MIT}`;
}

/** The licence notice of every npm package bundled into a chunk, appended
 *  after it as one legal comment: each package's name, version, licence
 *  and licence text. */
function notices(): Plugin {
  return {
    name: 'third-party-notices',
    generateBundle(_o, bundle) {
      for (const chunk of Object.values(bundle)) {
        if (chunk.type !== 'chunk') continue;
        const dirs = new Set(
          chunk.moduleIds.map((id) => packageDir(id)).filter((d): d is string => d !== null),
        );
        const entries = new Map<string, string>();
        for (const dir of dirs) {
          const pkg = JSON.parse(readFileSync(`${dir}/package.json`, 'utf8')) as Package;
          entries.set(
            `${pkg.name}@${pkg.version}`,
            `${pkg.name} ${pkg.version} (${pkg.license ?? 'no licence named'})\n\n${licenceText(dir, pkg)}`,
          );
        }
        if (!entries.size) continue;
        // Neither the comment nor the page's script element may end inside it.
        const body = [...entries.keys()]
          .sort()
          .map((k) => entries.get(k))
          .join('\n\n')
          .split('*/')
          .join('* /')
          .split('</')
          .join('<\\/');
        chunk.code += `\n/*! Third-party code bundled here:\n\n${body}\n*/\n`;
      }
    },
  };
}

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
      plugins: [kitExternals(name, sources), notices()],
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
export async function buildRuntimePackage(runtime: string): Promise<Map<string, string | Buffer>> {
  const dir = `embed-runtime/src/${runtime}`;
  const source = readFileSync(`${dir}/index.html`, 'utf8');
  const parts = [...source.matchAll(PART)].map((m) => m[1]);
  if (!parts.length) throw new Error(`${runtime}: index.html loads no ./<part>.ts script`);
  const out = new Map<string, string | Buffer>();
  for (const part of parts) {
    const result = await build({
      configFile: false,
      logLevel: 'silent',
      plugins: [runtimeKit(runtime), notices()],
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
  // A sample per required role, which a runtime extending it inherits.
  const samples = `${dir}/samples`;
  if (existsSync(samples)) {
    for (const f of readdirSync(samples).sort()) {
      out.set(`samples/${f}`, readFileSync(`${samples}/${f}`));
    }
  }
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
  // classic script, committed beside the built-ins.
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
