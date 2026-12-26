import { act, createElement, useLayoutEffect } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
  Channel: class {
    onmessage: (e: unknown) => void = () => {};
  },
}));

import { invoke, type Channel } from '@tauri-apps/api/core';
import { useCompile } from './useCompile';
import { useMainFile } from './useMainFile';
import { usePreviewDoc } from './usePreviewDoc';
import { heardMain } from './useSession';
import { useViewReport } from './useViewReport';
import { useWorkspace } from './useWorkspace';
import type { MainResolution, Request, SessionEvent } from '../lib/generated/api';
import { relInProject, workspace } from '../lib/workspace';

let channel: Channel<SessionEvent>;
/** The main file the service has, in every project. */
let main: string | null;
let rev = 0;
/** What the service says of it, which each time is newer. */
const resolution = (): MainResolution => ({
  rel: main,
  source: 'config',
  candidates: [],
  rev: ++rev,
});
/** How many compiles started, and the newest one's project and file. */
let jobs = 0;
let running: { root: string; main: string };

vi.mocked(invoke).mockImplementation(async (command, args) => {
  if (command === 'subscribe') {
    channel = (args as { channel: Channel<SessionEvent> }).channel;
    return null;
  }
  const { op, params } = (args as { req: Request }).req;
  switch (op) {
    case 'sessionInfo':
      return { op, result: { projects: [], updated: false } };
    case 'mainSet':
      main = params.rel;
      return { op, result: resolution() };
    case 'viewReport':
      // The comment of the only chapter names its main file.
      if (params.opened)
        choose(params.rootId!, params.rel === 'ch.tex' ? 'thesis.tex' : 'main.tex');
      return { op, result: null };
    case 'compileStart':
      running = { root: params.rootId, main: params.mainRel ?? main! };
      return {
        op,
        result: { job: `j${++jobs}`, mainRel: running.main, joined: false, prechecks: [] },
      };
  }
  return { op, result: [] };
});

const tell = (e: unknown) => channel.onmessage(e as SessionEvent);
/** `rel` becomes the main file, or it is told again: chosen by anyone, or found. */
function choose(root: string, rel: string | null) {
  main = rel;
  tell({ event: 'mainChanged', root, main: resolution() });
}
/** A compile of `rel` wrote its pdf. */
const wrote = (root: string, rel: string) =>
  tell({
    event: 'outputChanged',
    root,
    main: rel,
    stamp: { path: `/out/${root}/${rel}.pdf`, mtimeMs: 1, bytes: 1 },
  });
/** The newest compile of this window ends. */
function end() {
  wrote(running.root, running.main);
  const outcome = { kind: 'compile', status: 'success', message: '', diagnostics: [] };
  const pdfPath = `/out/${running.root}/${running.main}.pdf`;
  tell({
    event: 'job',
    root: running.root,
    job: {
      id: `j${jobs}`,
      kind: 'compile',
      main: running.main,
      state: { type: 'ended', outcome: { ...outcome, pdfPath } },
    },
  });
}

type Window = ReturnType<typeof useMainFile> & ReturnType<typeof useCompile>;
let hooks: Window;
/** The pdf on show, as `project/file`. */
let shown: string | null;
function Host() {
  const mainFile = useMainFile();
  const { project, active } = useWorkspace((w) => w);
  const rel = active && relInProject(workspace.get(), active.path);
  const reportView = useViewReport(project?.rootId ?? null, rel, !active?.fellBack);
  const compile = useCompile({
    mainDoc: mainFile.mainDoc,
    syncOverlays: async () => {},
    reportView,
  });
  const doc = usePreviewDoc(project?.rootId ?? null, compile.built, mainFile.mainDoc);
  useLayoutEffect(() => {
    hooks = { ...mainFile, ...compile };
    shown = doc && `${doc.source.rootId}/${doc.source.mainRel}`;
  });
  return null;
}

/** React draws nothing here, so an element that takes listeners is enough. */
function element() {
  const el = { nodeType: 1, tagName: 'DIV', addEventListener: () => {} };
  return Object.assign(el, { ownerDocument: el }) as unknown as HTMLElement;
}

const step = (does: () => unknown) =>
  act(async () => {
    does();
    await new Promise((done) => setTimeout(done, 5));
  });
/** Project `rootId` opens, as useProjectTree opens one. */
const open = (rootId: string) =>
  step(() => {
    workspace.setProject({ root: `/${rootId}`, rootId, watched: true });
    heardMain(rootId, resolution());
  });

let react: Root;
beforeEach(async () => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true);
  vi.stubGlobal('window', { HTMLIFrameElement: class {} });
  vi.stubGlobal('requestAnimationFrame', () => 0);
  main = 'main.tex';
  react = createRoot(element());
  await step(() => react.render(createElement(Host)));
  await open('a');
  await step(() => void hooks.compile());
  await step(end);
  expect(shown).toBe('a/main.tex');
});

afterEach(async () => {
  await step(() => react.unmount());
  workspace.drop('/a/ch.tex');
  workspace.drop('/a/other.tex');
  tell({ event: 'projectClosed', root: 'a' });
});

it.each<[string, (() => unknown)[], string | null]>([
  ['nothing until another main file has a pdf', [() => hooks.chooseMain('/a/b.tex')], null],
  [
    'the pdf another main file has from before',
    [() => wrote('a', 'b.tex'), () => hooks.chooseMain('/a/b.tex')],
    'a/b.tex',
  ],
  [
    'another main file once an agent compiles it',
    [() => choose('a', 'b.tex'), () => wrote('a', 'b.tex')],
    'a/b.tex',
  ],
  [
    'nothing until a renamed main file compiles again',
    [() => choose('a', 'paper.tex'), () => void hooks.compile()],
    null,
  ],
  ['nothing once the only main file is deleted', [() => choose('a', null)], null],
  [
    'the new main file when it was chosen while the old one compiled',
    [() => void hooks.compile(), () => choose('a', 'b.tex'), () => wrote('a', 'b.tex'), end],
    'a/b.tex',
  ],
  [
    'a file compiled by hand, also when the main file is found another way',
    [() => void hooks.handleCompileFile('/a/ch.tex'), end, () => choose('a', 'main.tex')],
    'a/ch.tex',
  ],
  [
    'a file compiled by hand, though the main file changed meanwhile',
    [() => void hooks.handleCompileFile('/a/ch.tex'), () => choose('a', 'b.tex'), end],
    'a/ch.tex',
  ],
  [
    'the main file chosen after a file was compiled by hand, and chosen back',
    [
      () => void hooks.handleCompileFile('/a/ch.tex'),
      end,
      () => choose('a', 'b.tex'),
      () => choose('a', 'main.tex'),
    ],
    'a/main.tex',
  ],
  [
    'the main file of the chapter opened just before the compile',
    [() => workspace.openBuffer('/a/ch.tex', ''), () => void hooks.compile(), end],
    'a/thesis.tex',
  ],
  [
    'the main file of a chapter that closed onto its neighbour',
    [
      () => workspace.openBuffer('/a/other.tex', ''),
      () => workspace.openBuffer('/a/ch.tex', ''),
      () => void hooks.compile(),
      end,
      () => workspace.drop('/a/ch.tex'),
      () => void hooks.compile(),
      end,
    ],
    'a/thesis.tex',
  ],
  [
    'the main file of the neighbour that a chapter closed onto, once it is opened',
    [
      () => workspace.openBuffer('/a/other.tex', ''),
      () => workspace.openBuffer('/a/ch.tex', ''),
      () => void hooks.compile(),
      () => workspace.drop('/a/ch.tex'),
      end,
      () => workspace.activate('/a/other.tex'),
      () => void hooks.compile(),
      end,
    ],
    'a/main.tex',
  ],
])('the preview shows %s', async (_, steps, expected) => {
  for (const does of steps) await step(does);
  expect(shown).toBe(expected);
});

it('each project shows its own main file, also when opened again', async () => {
  await step(() => void hooks.handleCompileFile('/a/ch.tex'));
  await step(end);
  await open('b');
  expect(shown).toBeNull();
  await open('a');
  expect(shown).toBe('a/main.tex');
});
