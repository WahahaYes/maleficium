import { createElement } from 'react';
import { renderToString } from 'react-dom/server';
import { beforeEach, expect, it, vi } from 'vitest';

/** The effects of the hook rendered last: a server render runs none. */
const effects = vi.hoisted(() => [] as (() => unknown)[]);
vi.mock('react', async (load) => ({
  ...(await load<typeof import('react')>()),
  useEffect: (effect: () => unknown) => void effects.push(effect),
}));
vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
  Channel: class {
    onmessage: (e: unknown) => void = () => {};
  },
}));
vi.mock('./useWorkspace', () => ({
  useWorkspace: (select: (s: WorkspaceState) => unknown) => select(workspace.get()),
}));
vi.mock('./useLatest', () => ({ useLatest: (rendered: unknown) => ({ current: rendered }) }));
vi.mock('./useSession', async (load) => ({
  ...(await load<typeof import('./useSession')>()),
  useSession: () => undefined,
}));

import { invoke } from '@tauri-apps/api/core';
import { useBufferManager } from './useBufferManager';
import { useCompile } from './useCompile';
import { useFileSelection } from './useFileSelection';
import { useProjectTree } from './useProjectTree';
import { useSynctex } from './useSynctex';
import type { TreeEntry } from '../lib/files';
import type { Request } from '../lib/generated/api';
import { fileIn } from '../lib/projectFile';
import { touchRecentProject } from '../lib/recentProjects';
import { saveOpen } from '../lib/saveOpen';
import { workspace, type WorkspaceState } from '../lib/workspace';

/** What the service was asked for, each as `operation project`. */
let calls: string[];
/** The call the service holds back, and what lets it go. */
let held: { call: string; go: Promise<void> } | null;
/** The calls the service refuses. */
let refused: string[];
let tree: TreeEntry[];
let deleted: string[];
/** What was saved, by file. */
let saved: Record<string, string>;

beforeEach(() => {
  vi.stubGlobal('requestAnimationFrame', () => 0);
  calls = [];
  held = null;
  refused = [];
  tree = [];
  deleted = [];
  saved = {};
  const kept = new Map<string, string>();
  vi.stubGlobal('localStorage', {
    getItem: (key: string) => kept.get(key) ?? null,
    setItem: (key: string, value: string) => void kept.set(key, value),
  });
  for (const path of workspace.get().buffers.keys()) workspace.drop(path);
  workspace.setProject(null);
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'subscribe') return null;
    const { op, params } = (args as { req: Request }).req;
    let id = '';
    if ('rootId' in params) id = params.rootId ?? '';
    else if ('path' in params) id = params.path.slice(params.path.lastIndexOf('/') + 1);
    else if ('template' in params) id = params.template ?? '';
    const main = {
      rel: id === 'last' ? null : `${id}.tex`,
      source: 'single',
      candidates: [],
      rev: 1,
    };
    calls.push(`${op} ${id}`);
    if (held?.call === `${op} ${id}`) await held.go;
    if (refused.includes(`${op} ${id}`)) throw 'disk full';
    switch (op) {
      case 'projectOpen':
        return {
          op,
          result: { rootId: id, path: params.path, main, watch: { state: 'watching' } },
        };
      case 'fileSave':
        saved[fileIn(id, params.rel)] = params.text;
        return { op, result: null };
      case 'mainSet':
        return { op, result: main };
      case 'fileList':
        return { op, result: [{ name: `${id}.tex`, entryType: 'file' }] };
      case 'trashList':
        return { op, result: [{ token: 't', rel: `${id}-deleted.tex` }] };
      case 'fileStat':
        return { op, result: { size: 1, mtimeMs: 1, isDir: false } };
      case 'fileRead':
        return { op, result: id };
      case 'outputInfo':
        return { op, result: { stamp: null } };
      case 'sessionInfo':
        return { op, result: { projects: [], updated: false, rev: 0 } };
      case 'templateCreate':
        return { op, result: { path: `/${id}`, main: `${id}.tex` } };
      case 'syncInverse':
        return { op, result: { rel: 'ch.tex', line: 1 } };
    }
    return { op, result: null };
  });
});

/** Hold back `call` until the returned function is called. */
function hold(call: string): () => void {
  let go!: () => void;
  held = { call, go: new Promise((done) => (go = done)) };
  return go;
}
const asked = (call: string) => vi.waitFor(() => expect(calls).toContain(call));

/** The window's hooks, with `syncOverlays` taking as long as `synced`. */
function windowHooks(synced: Promise<void> = Promise.resolve()) {
  let hooks!: ReturnType<typeof useProjectTree> &
    Pick<ReturnType<typeof useCompile>, 'compile'> &
    Pick<ReturnType<typeof useSynctex>, 'handleInverseSync'> & { launch: () => void };
  const Host = () => {
    const select = useFileSelection({ refreshRevisionCount: async () => {} });
    const { compile, warmCompile } = useCompile({
      mainFile: null,
      syncOverlays: () => synced,
      reportView: async () => {},
    });
    const { handleInverseSync } = useSynctex({
      source: fileIn('a', 'a.tex'),
      compiling: false,
      select,
      viewportRef: { current: null },
    });
    const { handleCloseAll } = useBufferManager();
    effects.length = 0;
    const project = useProjectTree({
      setTree: (entries) => (tree = entries),
      checkExternal: async () => {},
      setDeleted: (entries) => (deleted = entries.map((entry) => entry.rel)),
      handleSelect: select,
      warmCompile,
      closeAll: handleCloseAll,
      syncOverlays: async () => {},
    });
    const started = [...effects];
    const launch = () => started.forEach((effect) => effect());
    hooks = { ...project, compile, handleInverseSync, launch };
    return null;
  };
  renderToString(createElement(Host));
  return hooks;
}

/** Only from a usable cache, and the service has none: nothing compiles. */
const cached = { compile: false };

it.each(['projectOpen', 'mainSet', 'fileList', 'trashList', 'fileStat', 'fileRead'])(
  'the project opened last is the one that shows, though the %s of another answers after it',
  async (op) => {
    const { openRoot } = windowHooks();
    const go = hold(`${op} slow`);
    const first = openRoot('/slow', { ...cached, main: 'slow.tex' });
    await asked(`${op} slow`);
    await openRoot('/last', cached);
    const shown = workspace.get();
    go();
    await first;
    expect(workspace.get()).toEqual(shown);
    expect(shown).toMatchObject({ project: { root: '/last' }, active: null });
    expect(shown.buffers.size).toBe(0);
    expect(tree.map((entry) => entry.path)).toEqual([fileIn('last', 'last.tex')]);
    expect(deleted).toEqual(['last-deleted.tex']);
    // Whatever names a closed project opens it again.
    await asked('projectClose slow');
    expect(calls.filter((call) => call.endsWith(' slow')).pop()).toBe('projectClose slow');
    expect(calls).not.toContain('projectClose last');
  },
);

it('an open refused after a later one says nothing', async () => {
  const { openRoot } = windowHooks();
  refused = ['projectOpen gone'];
  const go = hold('projectOpen gone');
  const first = openRoot('/gone', cached);
  await openRoot('/last', cached);
  const shown = workspace.get();
  go();
  await first;
  expect(workspace.get()).toEqual(shown);
});

it('the welcome project gives way to one opened while it was written', async () => {
  const { openRoot, openWelcome } = windowHooks();
  const go = hold('templateCreate welcome');
  const welcome = openWelcome();
  await openRoot('/last', cached);
  go();
  await welcome;
  expect(workspace.get().project?.root).toBe('/last');
});

it.each([
  ['restores the last project, though another was refused meanwhile', ['projectOpen b'], '/a', 2],
  // Opened once, to see whether it is there.
  ['gives way to a project opened meanwhile', [], '/b', 1],
])('the launch %s', async (_, refuses, root, opens) => {
  touchRecentProject('/a');
  const { launch, openRoot } = windowHooks();
  refused = refuses;
  const go = hold('projectOpen a');
  launch();
  await asked('projectOpen a');
  await openRoot('/b', cached);
  go();
  await vi.waitFor(() => expect(workspace.get().project?.root).toBe(root));
  await new Promise((done) => setTimeout(done, 5));
  expect(workspace.get().project?.root).toBe(root);
  expect(calls.filter((call) => call === 'projectOpen a')).toHaveLength(opens);
});

it('a project inside one opened before saves its files as its own', async () => {
  const { openRoot } = windowHooks();
  await openRoot('/repo', cached);
  await openRoot('/repo/paper', cached);
  workspace.edit('typed');
  await saveOpen(workspace.get().active!.path);
  expect(saved).toEqual({ [fileIn('paper', 'paper.tex')]: 'typed' });
});

it('a figure and the files listed leave the view with their project', async () => {
  const { openRoot } = windowHooks();
  await openRoot('/a', cached);
  workspace.activate(fileIn('a', 'fig.png'), 'preview');
  hold('fileList b');
  void openRoot('/b', cached);
  await asked('fileList b');
  expect(workspace.get()).toMatchObject({ project: { root: '/b' }, active: null });
  expect(tree).toEqual([]);
});

it('a compile asked for just before a switch does not open the old project again', async () => {
  let synced!: () => void;
  const { openRoot, compile } = windowHooks(new Promise((done) => (synced = done)));
  await openRoot('/a', cached);
  const compiled = compile();
  await openRoot('/b', cached);
  synced();
  await compiled;
  expect(calls).not.toContain('compileStart a');
  expect(workspace.get().status).toMatch(/^preview will build/);
});

it('a click in the PDF opens no file once another project is open', async () => {
  const { openRoot, handleInverseSync } = windowHooks();
  await openRoot('/a', cached);
  const go = hold('syncInverse a');
  const clicked = handleInverseSync(1, 0, 0);
  await openRoot('/b', cached);
  go();
  await clicked;
  expect(workspace.get().active?.path).toBe(fileIn('b', 'b.tex'));
});

it.each([
  ['its messages', [], /^preview will build/],
  ['why its folder cannot be listed', ['fileList a'], /^could not list \/a/],
])('a new project adds to %s that its main file was not recorded', async (_, refuses, said) => {
  refused = ['mainSet a', ...refuses];
  await windowHooks().openRoot('/a', { ...cached, main: 'a.tex' });
  const unrecorded = 'main file not recorded: a.tex (disk full)';
  await vi.waitFor(() => expect(workspace.get().remark).toBe(unrecorded));
  expect(workspace.get().status).toMatch(said);
});
