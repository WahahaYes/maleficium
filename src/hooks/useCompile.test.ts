import { createElement } from 'react';
import { renderToString } from 'react-dom/server';
import { expect, it, vi } from 'vitest';

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
  Channel: class {
    onmessage: (e: unknown) => void = () => {};
  },
}));
vi.mock('../lib/autoCompile', async (load) => {
  const real = await load<typeof import('../lib/autoCompile')>();
  return { ...real, stepAuto: vi.fn(real.stepAuto) };
});
vi.mock('./useWorkspace', () => ({
  useWorkspace: (select: (s: WorkspaceState) => unknown) => select(workspace.get()),
}));
vi.mock('./useLatest', () => ({
  useLatest: (rendered: unknown) => ({
    get current() {
      return chosenMain ?? rendered;
    },
  }),
}));

import { invoke, type Channel } from '@tauri-apps/api/core';
import { useBufferSync } from './useBufferSync';
import { useCompile } from './useCompile';
import { stepAuto } from '../lib/autoCompile';
import { bindProjectRoot } from '../lib/fs-provider';
import type { Request, SessionEvent } from '../lib/generated/api';
import { setProjectIndex, type ProjectIndexProvider } from '../lib/project-index';
import { relInProject, workspace, type WorkspaceState } from '../lib/workspace';

/** The main file chosen since the hook rendered. */
let chosenMain: string | null = null;
/** The compiles the service was asked for, each as `project/main file`. */
let started: string[] = [];
let channel: Channel<SessionEvent>;

vi.mocked(invoke).mockImplementation(async (command, args) => {
  if (command === 'subscribe') {
    channel = (args as { channel: Channel<SessionEvent> }).channel;
    return null;
  }
  const { op, params } = (args as { req: Request }).req;
  if (op === 'fileSave') return { op, result: { stored: false, reason: 'unchanged' } };
  if (op === 'jobCancel') return { op, result: true };
  if (op !== 'compileStart') throw new Error(op);
  started.push(`${params.rootId}/${params.mainRel}`);
  const job = `j${started.length}`;
  return { op, result: { job, mainRel: 'main.tex', joined: false, prechecks: [], unsaved: [] } };
});

/** The hook's auto-compile scheduler as its last input left it. */
const auto = () => vi.mocked(stepAuto).mock.results.slice(-1)[0].value.state;

const settle = () => new Promise((done) => setTimeout(done, 5));

/** The last compile ends. */
async function end() {
  const [root] = started[started.length - 1].split('/');
  channel.onmessage({
    event: 'job',
    root,
    rev: 1,
    job: {
      id: `j${started.length}`,
      kind: 'compile',
      main: 'main.tex',
      actor: 'user',
      prechecks: [],
      progress: { firstCompile: false, phase: null, pass: 0, fetched: 0, fetchFailed: 0 },
      state: {
        type: 'ended',
        outcome: {
          kind: 'compile',
          status: 'success',
          message: '',
          failure: null,
          missing: null,
          diagnostics: [],
          truncated: 0,
          pdfPath: `/out/${root}.pdf`,
        },
      },
    },
  });
  await settle();
}

type Hook = ReturnType<typeof useCompile>;
/** The project opens, which compiles its main file. */
const open = (hook: Hook, rootId = 'a') =>
  void hook.warmCompile(`/${rootId}/main.tex`, { rootId, path: `/${rootId}` }, true);

it.each<[string, string[], (hook: Hook) => void, string[], string?]>([
  ['the project opened meanwhile compiles next', ['c', 'a'], open, ['c', 'a']],
  ['of several, the one still open', ['c', 'b', 'a'], open, ['c', 'a']],
  ['one left and opened again compiles again', ['a', 'b', 'a'], open, ['a', 'a']],
  ['a run of the open project answers its open', ['a'], open, ['a']],
  [
    'a file compiled by hand waits its turn',
    ['c', 'a'],
    (hook) => void hook.handleCompileFile('/a/other.tex'),
    ['c', 'a/other.tex'],
  ],
  [
    'the main file chosen while the open waits compiles',
    ['c', 'a'],
    open,
    ['c', 'a/chosen.tex'],
    '/a/chosen.tex',
  ],
  [
    'one Cancel stops the run and the one waiting',
    ['a', 'b', 'a'],
    (hook) => {
      open(hook);
      void hook.cancel();
    },
    ['a'],
  ],
])('%s', async (_, opens, ask, compiled, chosen) => {
  vi.stubGlobal('requestAnimationFrame', () => 0);
  started = [];
  chosenMain = null;
  let hook!: Hook;
  const Host = () => {
    hook = useCompile({ mainFile: null, mainDoc: null, syncOverlays: async () => {} });
    return null;
  };
  renderToString(createElement(Host));

  for (const [n, rootId] of opens.entries()) {
    workspace.setProject({ root: `/${rootId}`, rootId, watched: true });
    if (n < opens.length - 1) open(hook, rootId);
    else ask(hook);
    await settle();
  }
  ask(hook);
  await settle();
  chosenMain = chosen ?? null;
  // A save while the engine runs waits for its end, and for one compile only.
  hook.compileAfterSave('/a/main.tex');
  expect(auto()).toMatchObject({ running: true, queued: true });
  for (let n = 1; n <= compiled.length; n++) await end();
  expect(started).toEqual(compiled.map((c) => (c.includes('/') ? c : `${c}/main.tex`)));
  expect(auto().running).toBe(false);
  expect(auto().dueAt !== null).toBe(compiled.length === 1);
});

it.each([
  ['once the index has the saved text', () => settle(), null],
  ['though the index refuses it', () => Promise.reject(new Error('no index')), 'unsaved'],
  ['though the index never answers', () => new Promise(() => {}), 'unsaved'],
])('a compile starts %s', async (_, answer, shown) => {
  vi.stubGlobal('requestAnimationFrame', () => 0);
  started = [];
  chosenMain = null;
  const laid = new Map<string, string | null>();
  let slow = false;
  const index: Partial<ProjectIndexProvider> = {
    bufferSync: async (_root, rel, text) => {
      if (slow) await answer();
      laid.set(rel, text);
    },
  };
  setProjectIndex(index as ProjectIndexProvider);
  bindProjectRoot('s', '/s');
  workspace.setProject({ root: '/s', rootId: 's', watched: true });
  workspace.openBuffer('/s/main.tex', 'on disk');
  workspace.setText('/s/main.tex', 'unsaved');
  let hook!: ReturnType<typeof useCompile>;
  let sync!: ReturnType<typeof useBufferSync>;
  const Host = () => {
    const rel = (path: string) => relInProject(workspace.get(), path);
    sync = useBufferSync('s', workspace.get().buffers, rel);
    hook = useCompile({ mainFile: '/s/main.tex', mainDoc: null, syncOverlays: sync });
    return null;
  };
  renderToString(createElement(Host));
  await sync();
  expect(laid.get('main.tex')).toBe('unsaved');

  slow = true;
  workspace.setText('/s/main.tex', 'saved by the compile');
  const compiled = hook.compile();
  await vi.waitFor(() => expect(started).toEqual(['s/main.tex']), 3000);
  expect(laid.get('main.tex')).toBe(shown);
  await end();
  await compiled;
});
