import { createElement } from 'react';
import { renderToString } from 'react-dom/server';
import { beforeEach, expect, it, vi } from 'vitest';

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
vi.mock('./useSession', () => ({ useSession: () => undefined, hearsSession: () => true }));

import { invoke } from '@tauri-apps/api/core';
import { useBufferManager } from './useBufferManager';
import { useCompile } from './useCompile';
import { useFileSelection } from './useFileSelection';
import { useMainFile } from './useMainFile';
import { useProjectTree } from './useProjectTree';
import { setAppStore } from '../lib/app-store';
import { FileHistory } from '../lib/file-history';
import type { TreeEntry } from '../lib/files';
import { setProviders, type DialogProvider } from '../lib/fs-provider';
import { desktopFs } from '../lib/fs-provider.tauri';
import type { Request } from '../lib/generated/api';
import { workspace, type WorkspaceState } from '../lib/workspace';

/** What the service was asked for, each as `operation project`. */
let calls: string[];
/** The call the service holds back, and what lets it go. */
let held: { call: string; go: Promise<void> } | null;
/** Whether the service can record a main file. */
let recorded: boolean;
let tree: TreeEntry[];

beforeEach(() => {
  vi.stubGlobal('requestAnimationFrame', () => 0);
  calls = [];
  held = null;
  recorded = true;
  tree = [];
  const kept = new Map<string, string>();
  setAppStore({
    get: (key) => kept.get(key) ?? null,
    set: (key, value) => void kept.set(key, value),
    remove: (key) => void kept.delete(key),
  });
  setProviders({ fs: desktopFs, dialog: {} as DialogProvider });
  for (const path of workspace.get().buffers.keys()) workspace.drop(path);
  workspace.setProject(null);
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'subscribe') return null;
    const { op, params } = (args as { req: Request }).req;
    const id = 'rootId' in params ? params.rootId : 'path' in params ? params.path.slice(1) : '';
    calls.push(`${op} ${id}`);
    if (held?.call === `${op} ${id}`) await held.go;
    switch (op) {
      case 'projectOpen':
        return { op, result: { rootId: id, path: `/${id}`, watch: { state: 'watching' } } };
      case 'fileList':
        return { op, result: [{ name: `${id}.tex`, entryType: 'file' }] };
      case 'mainResolve':
        return id === 'last'
          ? { op, result: { main: null, source: 'none', candidates: [] } }
          : { op, result: { main: `/${id}/${id}.tex`, source: 'single', candidates: [] } };
      case 'fileStat':
        return { op, result: { size: 1, mtimeMs: 1, isFile: true, isDir: false } };
      case 'fileRead':
        return { op, result: id };
      case 'mainSet':
        if (!recorded) throw 'disk full';
    }
    return { op, result: null };
  });
});

/** The window's hooks, with `syncOverlays` taking as long as `synced`. */
function windowHooks(synced: Promise<void> = Promise.resolve()) {
  let hooks!: ReturnType<typeof useProjectTree> & Pick<ReturnType<typeof useCompile>, 'compile'>;
  const Host = () => {
    const { resolveMain, refreshMain, clearMain } = useMainFile();
    const { compile } = useCompile({ mainFile: '/a/a.tex', syncOverlays: () => synced });
    const project = useProjectTree({
      setTree: (entries) => (tree = entries),
      checkExternal: async () => {},
      trash: new FileHistory(),
      resolveMain,
      refreshMain,
      clearMainFile: clearMain,
      handleSelect: useFileSelection({ refreshRevisionCount: async () => {}, resolveMain }),
      warmCompile: async () => {},
      closeAll: useBufferManager().handleCloseAll,
      syncOverlays: async () => {},
    });
    hooks = { ...project, compile };
    return null;
  };
  renderToString(createElement(Host));
  return hooks;
}

it.each(['projectOpen slow', 'fileList slow', 'mainResolve slow', 'fileRead slow'])(
  'the project opened last is the one that shows, though %s answers after it',
  async (call) => {
    const { openRoot } = windowHooks();
    let go!: () => void;
    held = { call, go: new Promise((done) => (go = done)) };
    const first = openRoot('/slow');
    await vi.waitFor(() => expect(calls).toContain(call));
    await openRoot('/last');
    const shown = workspace.get();
    go();
    await first;
    expect(workspace.get()).toEqual(shown);
    expect(shown).toMatchObject({ project: { root: '/last' }, active: null });
    expect(shown.buffers.size).toBe(0);
    expect(tree.map((entry) => entry.path)).toEqual(['/last/last.tex']);
    await vi.waitFor(() => expect(calls).toContain('projectClose slow'));
    expect(calls).not.toContain('projectClose last');
  },
);

it('a figure leaves the view with its project', async () => {
  const { openRoot } = windowHooks();
  await openRoot('/a');
  workspace.activate('/a/fig.png', 'preview');
  held = { call: 'fileList b', go: new Promise(() => {}) };
  void openRoot('/b');
  await vi.waitFor(() => expect(calls).toContain('fileList b'));
  expect(workspace.get()).toMatchObject({ project: { root: '/b' }, active: null });
});

it('a compile asked for just before a switch does not open the old project again', async () => {
  let synced!: () => void;
  const { openRoot, compile } = windowHooks(new Promise((done) => (synced = done)));
  await openRoot('/a');
  const compiled = compile();
  await openRoot('/b');
  synced();
  await compiled;
  expect(calls).not.toContain('compileStart a');
  expect(workspace.get().status).toBe('loaded /b/b.tex');
});

it('a new project says when its main file could not be recorded', async () => {
  recorded = false;
  await windowHooks().openRoot('/a', { main: 'a.tex' });
  await vi.waitFor(() =>
    expect(workspace.get().status).toBe('main file not recorded: a.tex (disk full)'),
  );
});
