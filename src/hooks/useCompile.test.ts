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

import { invoke, type Channel } from '@tauri-apps/api/core';
import { useBufferSync } from './useBufferSync';
import { useCompile } from './useCompile';
import { stepAuto } from '../lib/autoCompile';
import { bindProjectRoot } from '../lib/fs-provider';
import type { Request, SessionEvent } from '../lib/generated/api';
import { setProjectIndex, type ProjectIndexProvider } from '../lib/project-index';
import { relInProject, workspace, type WorkspaceState } from '../lib/workspace';

/** The compiles the service was asked for, by project. */
let started: string[] = [];
let channel: Channel<SessionEvent>;

vi.mocked(invoke).mockImplementation(async (command, args) => {
  if (command === 'subscribe') {
    channel = (args as { channel: Channel<SessionEvent> }).channel;
    return null;
  }
  const { op, params } = (args as { req: Request }).req;
  if (op === 'fileSave') return { op, result: { stored: false, reason: 'unchanged' } };
  if (op !== 'compileStart') throw new Error(op);
  started.push(params.rootId);
  const job = `j${started.length}`;
  return { op, result: { job, mainRel: 'main.tex', joined: false, prechecks: [], unsaved: [] } };
});

/** The hook's auto-compile scheduler as its last input left it. */
const auto = () => vi.mocked(stepAuto).mock.results.slice(-1)[0].value.state;

const settle = () => new Promise((done) => setTimeout(done, 5));

/** The last compile ends. */
async function end() {
  const root = started[started.length - 1];
  channel.onmessage({
    event: 'job',
    job: `j${started.length}`,
    kind: 'compile',
    root,
    main: 'main.tex',
    actor: 'user',
    update: {
      type: 'done',
      kind: 'compile',
      status: 'success',
      message: '',
      failure: null,
      missing: null,
      diagnostics: [],
      pdfPath: `/out/${root}.pdf`,
    },
  } as SessionEvent);
  await settle();
}

it.each([
  ['the project opened meanwhile compiles next', ['c', 'a'], ['c', 'a']],
  ['of several, the one still open', ['c', 'b', 'a'], ['c', 'a']],
  ['one left and opened again compiles again', ['a', 'b', 'a'], ['a', 'a']],
  ['a run of the open project answers its open', ['a'], ['a']],
])('%s', async (_, opens, compiled) => {
  vi.stubGlobal('requestAnimationFrame', () => 0);
  started = [];
  let hook!: ReturnType<typeof useCompile>;
  const Host = () => {
    hook = useCompile({ mainFile: null, setLogCollapsed: () => {}, syncOverlays: async () => {} });
    return null;
  };
  renderToString(createElement(Host));

  for (const rootId of opens) {
    const root = `/${rootId}`;
    workspace.setProject({ root, rootId, watched: true });
    void hook.warmCompile(`${root}/main.tex`, { rootId, path: root }, true);
    await settle();
  }
  void hook.warmCompile(`/a/main.tex`, { rootId: 'a', path: '/a' }, true);
  await settle();
  // A save while the engine runs waits for its end, and for one compile only.
  hook.compileAfterSave('/a/main.tex');
  expect(auto()).toMatchObject({ running: true, queued: true });
  for (let n = 1; n <= compiled.length; n++) await end();
  expect(started).toEqual(compiled);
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
    hook = useCompile({ mainFile: '/s/main.tex', setLogCollapsed: () => {}, syncOverlays: sync });
    return null;
  };
  renderToString(createElement(Host));
  await sync();
  expect(laid.get('main.tex')).toBe('unsaved');

  slow = true;
  workspace.setText('/s/main.tex', 'saved by the compile');
  const compiled = hook.compile();
  await vi.waitFor(() => expect(started).toEqual(['s']), 3000);
  expect(laid.get('main.tex')).toBe(shown);
  await end();
  await compiled;
});
