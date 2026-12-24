import { createElement } from 'react';
import { renderToString } from 'react-dom/server';
import { expect, it, vi } from 'vitest';

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
  Channel: class {
    onmessage: (e: unknown) => void = () => {};
  },
}));
vi.mock('./useWorkspace', () => ({
  useWorkspace: (select: (s: WorkspaceState) => unknown) => select(workspace.get()),
}));

import { invoke, type Channel } from '@tauri-apps/api/core';
import { useCompile } from './useCompile';
import { INITIAL_AUTO, stepAuto } from '../lib/autoCompile';
import { transport } from '../lib/event-transport';
import type { Request, SessionEvent } from '../lib/generated/api';
import { onPdf } from '../lib/preview-bus';
import { workspace, type WorkspaceState } from '../lib/workspace';

/** The compiles the service was asked for, by project. */
let started: string[] = [];
let channel: Channel<SessionEvent>;

vi.mocked(invoke).mockImplementation(async (command, args) => {
  if (command === 'subscribe') {
    channel = (args as { channel: Channel<SessionEvent> }).channel;
    return null;
  }
  const { op, params } = (args as { req: Request }).req;
  if (op !== 'compileStart') throw new Error(op);
  started.push(params.rootId);
  const job = `j${started.length}`;
  return { op, result: { job, mainRel: 'main.tex', joined: false, prechecks: [], unsaved: [] } };
});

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
  ['the project opened meanwhile compiles next', ['c', 'a'], ['c', 'a'], ['a']],
  ['of several, the one still open', ['c', 'b', 'a'], ['c', 'a'], ['a']],
  [
    'one left and opened again shows its run, then compiles',
    ['a', 'b', 'a'],
    ['a', 'a'],
    ['a', 'a'],
  ],
  ['a run of the open project answers its open', ['a'], ['a'], ['a']],
])('%s', async (_, opens, compiled, shown) => {
  vi.stubGlobal('requestAnimationFrame', () => 0);
  started = [];
  const pdfs: string[] = [];
  let auto = INITIAL_AUTO;
  const offPdf = onPdf((d) => pdfs.push(d.source!.rootId));
  const offBus = transport().subscribe(({ event: { action } }) => {
    if (action === 'compile.start') auto = stepAuto(auto, { kind: 'start' }).state;
    if (action === 'compile.finish') auto = stepAuto(auto, { kind: 'finish', at: 0 }).state;
  });
  let hook!: ReturnType<typeof useCompile>;
  const Host = () => {
    hook = useCompile({ mainFile: null, setLogCollapsed: () => {} });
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
  auto = stepAuto(auto, { kind: 'save', at: 0 }).state;
  expect(auto).toMatchObject({ running: true, queued: true });
  for (let n = 1; n <= compiled.length; n++) await end();
  expect(started).toEqual(compiled);
  expect(pdfs).toEqual(shown);
  expect(auto.running).toBe(false);
  expect(auto.dueAt !== null).toBe(compiled.length === 1);
  offPdf();
  offBus();
});
