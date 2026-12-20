// Offline pins: a built-in ships as a package (index.html and its classic
// parts) over kit modules that carry every library, all folded into the
// widget's document, so nothing may reference the network, and every vendored
// library must carry a permissive license (RULES section 5, recorded in NOTICE).
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { RUNTIMES } from '../vite.config';

// URL-shaped strings that vendored libraries carry but never load: XML
// namespaces, a default `$schema` value, and a comment. Adding to this list is
// a review decision; a new URL in a built runtime fails the test below.
const INERT = new Set([
  'http://www.w3.org/2000/svg',
  'http://www.w3.org/2000/xmlns/',
  'http://www.w3.org/1999/xlink',
  'https://vega.github.io/schema/vega/v6.json',
  'https://github.com/vega/vega-lite/issues/2415',
  'http://www.w3.org/1999/xhtml',
  'https://jcgt.org/published/0007/04/01/', // a citation in three.js
  // plotly.js: a namespace, links in its attribute descriptions, and three
  // config defaults that stay off: the logo link (displaylogo false), the
  // Chart Studio button (off by default; form-action 'none'), and geo traces'
  // topojson (not registered; connect-src 'none').
  'http://www.w3.org/XML/1998/namespace',
  'https://developer.mozilla.org/en-US/docs/Web/CSS/text-shadow',
  'https://developer.mozilla.org/en-US/docs/Web/SVG/Attribute/fill-rule',
  'https://www.w3.org/TR/css-color-4/#named-colors',
  'https://github.com/d3/d3-format/tree/v1.4.5#d3-format',
  'https://github.com/d3/d3-time-format/tree/v2.2.3#locale_format',
  'https://github.com/d3/d3-hierarchy#treemap-tiling',
  'https://github.com/d3/d3-hierarchy/blob/v3.1.1/README.md#squarify_ratio',
  'https://plotly.com/javascript/plotlyjs-events/#event-data',
  'https://plotly.com/javascript/animations/',
  'https://sites.google.com/site/davidsstatistics/home/notched-box-plots',
  'http://jse.amstat.org/v14n3/langford.html',
  'https://plotly.com/',
  'https://cloud.plotly.com/newchart',
  'https://cdn.plot.ly/un/',
  // Links inside the licence texts of the third-party notice.
  'https://github.com/scijs/integrate-adaptive-simpson',
  'http://www.apache.org/licenses/LICENSE-2.0',
  'http://unlicense.org',
  'https://github.com/d3/d3-color',
]);
const URL_RE = /(?:https?|wss?|ftp):\/\/[^\s"'`)\\<>]+|\/\/[a-z0-9-]+(?:\.[a-z0-9-]+)+\//gi;
const externalUrls = (html: string) =>
  [...new Set((html.match(URL_RE) ?? []).map((u) => u.replace(/[.,;]+$/, '')))].filter(
    (u) => !INERT.has(u),
  );
/** Load positions in a built runtime: a tag that fetches, an @import, a worker, a refresh, a remote url(). */
function loads(html: string): string[] {
  const found: string[] = [];
  const tag =
    /<(?:script|img|iframe|link|source|video|audio|embed|object)\b[^>]*\b(?:src|href|data)=/gi;
  found.push(...(html.match(tag) ?? []));
  const rest =
    /@import|importScripts|new Worker\(|<meta[^>]+http-equiv=["']?refresh|url\(\s*["']?(?:https?:|\/\/)/gi;
  found.push(...(html.match(rest) ?? []));
  return found;
}
const built = (name: string) => readFileSync(`embed-runtime/built/${name}/index.html`, 'utf8');
/** A built package's files by path: index.html, its parts and its samples. */
const packageFiles = (name: string) =>
  sourceFiles(`embed-runtime/built/${name}`, /./).map(
    (p) => [p.slice(`embed-runtime/built/${name}/`.length), readFileSync(p, 'utf8')] as const,
  );
/** The built kit modules: each a classic script carrying its libraries. */
const KIT = readdirSync('embed-runtime/built/kit').filter((f) => f.endsWith('.js'));
const kitModule = (f: string) => readFileSync(`embed-runtime/built/kit/${f}`, 'utf8');
/** What a classic script may not hold: a module graph. */
const MODULE = /\bimport\s*\(|\bimport\.meta|^\s*import\s|^\s*export\s/m;

/** The files under `dir` whose names match `keep` (default: first-party source). */
function sourceFiles(dir: string, keep = /\.(ts|html|css)$/): string[] {
  return readdirSync(dir).flatMap((f) => {
    const p = join(dir, f);
    if (statSync(p).isDirectory()) return sourceFiles(p, keep);
    return keep.test(f) && !f.endsWith('.test.ts') ? [p] : [];
  });
}

describe('no external URLs', () => {
  it('first-party runtime source has none', () => {
    for (const f of sourceFiles('embed-runtime/src')) {
      expect(readFileSync(f, 'utf8').match(URL_RE) ?? [], f).toEqual([]);
    }
  });

  it.each(RUNTIMES)('the built %s package has no URL beyond the inert allowlist', (name) => {
    for (const [f, text] of packageFiles(name)) {
      expect(externalUrls(text), `unexpected URL in ${name}/${f}`).toEqual([]);
    }
  });

  it.each(KIT)('the kit module %s has no URL beyond the inert allowlist', (f) => {
    expect(externalUrls(kitModule(f)), `unexpected URL in kit/${f}`).toEqual([]);
  });

  it.each(RUNTIMES)(
    'the built %s package loads only its own parts: no other src, href, import or worker',
    (name) => {
      const files = packageFiles(name);
      const html = built(name);
      const parts = [...html.matchAll(/<script src="\.\/([a-z][a-z0-9-]*\.js)"><\/script>/g)];
      expect(parts.length, name).toBeGreaterThan(0);
      for (const [, part] of parts) {
        expect(
          files.map(([f]) => f),
          name,
        ).toContain(part);
      }
      const rest = parts.reduce((h, [tag]) => h.replace(tag, ''), html);
      expect(loads(rest), name).toEqual([]);
      for (const [f, text] of files.filter(([f]) => f.endsWith('.js'))) {
        expect(loads(text), `${name}/${f}`).toEqual([]);
      }
    },
  );

  it.each(RUNTIMES)('the built %s package is classic scripts only', (name) => {
    expect(built(name)).not.toMatch(/type=["']module["']/);
    for (const [f, text] of packageFiles(name).filter(([f]) => f.endsWith('.js'))) {
      expect(text, `${name}/${f}`).not.toMatch(MODULE);
    }
  });

  it.each(KIT)('the kit module %s loads nothing and is a classic script', (f) => {
    expect(loads(kitModule(f)), f).toEqual([]);
    expect(kitModule(f), f).not.toMatch(MODULE);
  });

  // Red control: the same checks must fail a runtime that pulls a library from a CDN.
  it('red control: a runtime that loads three.js from a CDN trips both greps', () => {
    const bad = built('video').replace(
      '<body>',
      '<body><script src="https://cdn.jsdelivr.net/npm/three@0.186.1/build/three.module.js"></script>',
    );
    expect(externalUrls(bad)).toContain(
      'https://cdn.jsdelivr.net/npm/three@0.186.1/build/three.module.js',
    );
    expect(loads(bad).length).toBeGreaterThan(0);
    expect(loads('<link rel="stylesheet" href="x.css"><style>@import "y.css"</style>').length).toBe(
      2,
    );
  });
});

describe('vendored licenses', () => {
  // RULES section 5 allows permissive licenses in what the built-ins ship.
  const ALLOWED = new Set([
    'MIT',
    'MIT-0',
    'BSD-2-Clause',
    'BSD-3-Clause',
    'Apache-2.0',
    'ISC',
    'Zlib',
    '0BSD',
    'CC0-1.0',
    'Unlicense',
  ]);
  type Lock = {
    packages: Record<string, { license?: string; dependencies?: Record<string, string> }>;
    dependencies?: Record<string, { license?: string; requires?: Record<string, string> }>;
  };
  const lock = JSON.parse(readFileSync('package-lock.json', 'utf8')) as Lock;

  /** Every package reachable from the roots through the lockfile's dependencies. */
  function closure(roots: string[]): Map<string, string> {
    // A dependency may live only on a nested hoist path (e.g. ansi-styles
    // under wrap-ansi when nothing needs it at the top level), or in the
    // legacy lockfile `dependencies` section: fall back to both.
    const resolveEntry = (name: string) => {
      const exact = lock.packages[`node_modules/${name}`];
      if (exact) return exact;
      const nested = Object.keys(lock.packages).find((k) => k.endsWith(`node_modules/${name}`));
      if (nested) return lock.packages[nested];
      const legacy = lock.dependencies?.[name];
      if (legacy) return { license: legacy.license, dependencies: legacy.requires };
      return undefined;
    };
    const seen = new Map<string, string>();
    const queue = [...roots];
    while (queue.length) {
      const name = queue.pop()!;
      if (seen.has(name)) continue;
      const entry = resolveEntry(name);
      expect(entry, `${name} is in the lockfile`).toBeDefined();
      if (!entry) continue;
      seen.set(name, entry.license ?? 'MISSING');
      queue.push(...Object.keys(entry.dependencies ?? {}));
    }
    return seen;
  }

  it('the vega, vega-lite and vega-interpreter closure is permissive and complete', () => {
    const seen = closure(['vega', 'vega-lite', 'vega-interpreter']);
    expect(seen.size).toBeGreaterThan(50);
    const bad = [...seen].filter(([, l]) => !ALLOWED.has(l));
    expect(bad, 'packages outside the permissive allowlist').toEqual([]);
  });

  it('three.js is MIT, has no dependencies, and its types closure is permissive', () => {
    expect(closure(['three'])).toEqual(new Map([['three', 'MIT']]));
    // @types/three is build-time only (never inlined); its closure is checked all the same.
    const types = closure(['@types/three']);
    expect(types.size).toBeGreaterThan(3);
    expect([...types].filter(([, l]) => !ALLOWED.has(l))).toEqual([]);
  });

  it('the lockfile pins the declared runtime libraries', () => {
    const pkg = JSON.parse(readFileSync('package.json', 'utf8')) as {
      devDependencies: Record<string, string>;
    };
    for (const dep of ['vega', 'vega-lite', 'vega-interpreter', 'three', '@types/three']) {
      expect(pkg.devDependencies[dep], dep).toBeDefined();
    }
  });
});
