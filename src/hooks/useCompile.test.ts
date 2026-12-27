import { act, createElement, useEffect, useLayoutEffect } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
  convertFileSrc: (token: string) => token,
  Channel: class {
    onmessage: (e: unknown) => void = () => {};
  },
}));
vi.mock('../lib/dialogs.tauri', () => ({ confirm: vi.fn(), refuse: vi.fn() }));

import { invoke, type Channel } from '@tauri-apps/api/core';
import { useArticleSync } from './useArticleSync';
import { useBufferSync } from './useBufferSync';
import { useCompile } from './useCompile';
import { useMainFile } from './useMainFile';
import { useTexFiles } from './useTexFiles';
import { usePreviewDoc } from './usePreviewDoc';
import { heardMain, readSession } from './useSession';
import { useViewReport } from './useViewReport';
import { useWorkspace } from './useWorkspace';
import { shouldLoadArticle } from '../lib/article';
import { confirm, refuse } from '../lib/dialogs.tauri';
import { fileIn } from '../lib/projectFile';
import type {
  Actor,
  CompileOutcome,
  JobInfo,
  MainResolution,
  Request,
  SessionEvent,
} from '../lib/generated/api';
import type { Finding } from '../lib/generated/structure';
import { workspace } from '../lib/workspace';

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
/** The compiles the service was asked for, and how many events told of them. */
let jobs: { root: string; job: JobInfo }[] = [];
let jobRev = 0;
let lastId = 0;
/** What the checks before a compile find. */
let prechecks: Finding[];
/** What holds back a start, as the checks before a compile do. */
let checked: Promise<void>;
/** The TeX files are on the computer. */
let tex: boolean;
/** The articles that were built. */
let articles: string[];
/** What the index has of each file that is not saved. */
const laid = new Map<string, string | null>();
/** What holds back the index. */
let indexed: () => Promise<unknown>;

/** The events on their way, while they come later than the answers. */
let late: SessionEvent[] | null = null;
const tell = (e: SessionEvent) => void (late ? late.push(e) : channel.onmessage(e));
/** A job is in `state` now, which the window hears of unless `silent`. */
function move(entry: (typeof jobs)[number], state: JobInfo['state'], silent = false) {
  entry.job = { ...entry.job, state };
  jobRev += 1;
  if (!silent) tell({ event: 'job', rootId: entry.root, rev: jobRev, job: entry.job });
}
const inState = (type: JobInfo['state']['type'], file: string) =>
  jobs.find(({ root, job }) => `${root}/${job.main}` === file && job.state.type === type);
const NOW = 1_000_000;

/** `actor` asks for a compile of `file`, as `project/file`: it runs, waits behind one, or is that. */
function start(file: string, actor: Actor = 'agent', silent = false): string {
  const waits = inState('waiting', file);
  if (waits) {
    // It has the findings of the start that joins it.
    waits.job = { ...waits.job, prechecks };
    move(waits, waits.job.state, silent);
    return waits.job.id;
  }
  const [root, rel] = file.split('/');
  const progress = { phase: null, pass: 0 };
  const job: JobInfo = {
    id: `j${++lastId}`,
    kind: 'compile',
    main: rel,
    actor,
    prechecks,
    progress,
    state: { type: 'waiting' },
  };
  const entry = { root, job };
  const behind = inState('running', file);
  jobs.push(entry);
  move(entry, behind ? job.state : { type: 'running', sinceMs: NOW }, silent);
  return job.id;
}

/** The compile of `file` that runs ends, and the one behind it begins. */
function end(file: string, status: CompileOutcome['status'] = 'success', silent = false) {
  const pdfPath = `/out/${file}.pdf`;
  const good = status === 'success';
  if (good && !silent) wrote(file);
  const outcome = {
    kind: 'compile' as const,
    status,
    failure: good ? null : ('engine-error' as const),
    message: good ? '' : `${status}: ${file}`,
    missing: null,
    diagnostics: [],
    truncated: 0,
    pdfPath: good ? pdfPath : null,
  };
  move(inState('running', file)!, { type: 'ended', outcome }, silent);
  const next = inState('waiting', file);
  if (next) move(next, { type: 'running', sinceMs: NOW }, silent);
}
let writes = 0;
/** A compile of `file` wrote its pdf. */
function wrote(file: string) {
  const [root, rel] = file.split('/');
  const stamp = { path: `/out/${file}.pdf`, mtimeMs: ++writes, bytes: 1 };
  tell({ event: 'outputChanged', rootId: root, main: rel, stamp });
}
/** `rel` becomes the main file, or it is told again: chosen by anyone, or found. */
function choose(root: string, rel: string | null) {
  main = rel;
  tell({ event: 'mainChanged', rootId: root, main: resolution() });
}
/** The compiles asked for and not yet begun or ended, and those that run. */
const open = () =>
  jobs
    .filter(({ job }) => job.state.type !== 'ended')
    .map(({ root, job }) => `${root}/${job.main} ${job.state.type}`);

vi.mocked(invoke).mockImplementation(async (command, args) => {
  if (command === 'subscribe') {
    channel = (args as { channel: Channel<SessionEvent> }).channel;
    return null;
  }
  if (command === 'article_open') {
    const { params } = args as { params: { rootId: string; mainRel: string } };
    articles.push(`${params.rootId}/${params.mainRel}`);
    return { token: `${articles.length}`, anchors: [] };
  }
  const { op, params } = (args as { req: Request }).req;
  switch (op) {
    case 'sessionInfo': {
      const compiles = (root: string) => jobs.filter((j) => j.root === root).map((j) => j.job);
      const projects = ['a', 'b'].map((rootId) => ({
        rootId,
        main: { ...resolution(), rev: 0 },
        compiles: compiles(rootId),
      }));
      const texInstall = tex ? undefined : { downloadBytes: 1_506_521_641, installedBytes: 3e9 };
      return { op, result: { projects, updated: false, rev: jobRev, texInstall } };
    }
    case 'texRemovable':
      if (inState('running', 'a/main.tex')) throw 'A compile is using the TeX files.';
      return { op, result: { folder: '/tex', bytes: 3e9 } };
    case 'texRemove':
      tex = false;
      return { op, result: null };
    case 'outputInfo':
      return { op, result: { stamp: null } };
    case 'mainSet':
      main = params.rel;
      return { op, result: resolution() };
    case 'viewReport':
      // The comment of the only chapter names its main file.
      if (params.opened && main)
        choose(params.rootId!, params.rel === 'ch.tex' ? 'thesis.tex' : 'main.tex');
      return { op, result: null };
    case 'compileStart': {
      await checked;
      if (!params.mainRel && !main) throw 'no main file';
      const mainRel = params.mainRel ?? main!;
      const joined = inState('waiting', `${params.rootId}/${mainRel}`) !== undefined;
      const job = start(`${params.rootId}/${mainRel}`, 'user');
      return { op, result: { job, mainRel, joined, prechecks, unsaved: [] } };
    }
    case 'jobCancel': {
      const { root, job } = jobs.find((j) => j.job.id === params.job)!;
      const entry = inState(job.state.type, `${root}/${job.main}`)!;
      if (job.state.type === 'waiting') jobs = jobs.filter((j) => j !== entry);
      else end(`${root}/${job.main}`, 'cancelled');
      return { op, result: null };
    }
    case 'bufferSync':
      await indexed();
      laid.set(params.rel, params.text);
      return { op, result: null };
    case 'fileSave':
      return { op, result: null };
  }
  return { op, result: [] };
});

type Window = Pick<ReturnType<typeof useMainFile>, 'chooseMain'> &
  ReturnType<typeof useCompile> & {
    texFiles: ReturnType<typeof useTexFiles>;
    articleError: string | null;
  };
let hooks: Window;
/** The pdf on show, as `project/file`. */
let shown: string | null;
/** How the status line reads. */
const line = () => `${hooks.status.phase}: ${hooks.status.message}`;

/** The window with its Article tab open. */
function Host() {
  const { mainFile, chooseMain } = useMainFile();
  const { project, active, buffers } = useWorkspace((w) => w);
  const projectId = project?.rootId ?? null;
  const reportView = useViewReport(active?.path ?? null, !active?.fellBack);
  const syncOverlays = useBufferSync(projectId, buffers);
  const compile = useCompile({ mainFile, syncOverlays, reportView });
  const texFiles = useTexFiles({
    canCompile: mainFile !== null,
    compiling: compile.mainCompiling,
    compile: compile.compile,
  });
  const doc = usePreviewDoc(compile.view);
  const { article, stamp, loadNow } = useArticleSync({
    mainFile,
    projectId,
    currentLine: 1,
    sections: [],
  });
  const busy = compile.mainCompiling || article.loading;
  const loads = shouldLoadArticle(true, article.stamp, stamp, busy);
  useEffect(() => {
    if (loads) loadNow();
  }, [loads, loadNow]);
  useLayoutEffect(() => {
    hooks = { chooseMain, ...compile, texFiles, articleError: article.error };
    shown = doc && doc.source;
  });
  return null;
}

/** React draws nothing here, so an element that takes listeners is enough. */
function element() {
  const el = { nodeType: 1, tagName: 'DIV', addEventListener: () => {} };
  return Object.assign(el, { ownerDocument: el }) as unknown as HTMLElement;
}

const step = (does: () => unknown, ms = 5) =>
  act(async () => {
    does();
    await vi.advanceTimersByTimeAsync(ms);
  });
/** Project `rootId` opens, as useProjectTree opens one. */
const openProject = (rootId: string) =>
  step(() => {
    workspace.setProject({ root: `/${rootId}`, rootId, watched: true });
    heardMain(rootId, resolution());
    void readSession();
    workspace.setStatus('opened');
    void hooks.warmCompile(fileIn(rootId, 'main.tex'), false);
  });

let react: Root;
beforeEach(async () => {
  vi.useFakeTimers({ now: NOW });
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true);
  vi.stubGlobal('window', { HTMLIFrameElement: class {} });
  vi.stubGlobal('requestAnimationFrame', () => 0);
  main = 'main.tex';
  tex = true;
  jobs = [];
  prechecks = [];
  checked = Promise.resolve();
  indexed = async () => {};
  articles = [];
  react = createRoot(element());
  await step(() => react.render(createElement(Host)));
  await openProject('a');
  await step(() => void hooks.compile());
  await step(() => end('a/main.tex'));
  expect(shown).toBe('a/main.tex');
});

afterEach(async () => {
  await step(() => react.unmount());
  for (const path of workspace.get().buffers.keys()) workspace.drop(path);
  for (const rootId of ['a', 'b']) tell({ event: 'projectClosed', rootId });
  vi.useRealTimers();
});

it.each<[string, (() => unknown)[], string | null]>([
  [
    'nothing until another main file has a pdf',
    [() => hooks.chooseMain(fileIn('a', 'b.tex'))],
    null,
  ],
  [
    'the pdf another main file has from before',
    [() => wrote('a/b.tex'), () => hooks.chooseMain(fileIn('a', 'b.tex'))],
    'a/b.tex',
  ],
  [
    'another main file once an agent compiles it',
    [() => choose('a', 'b.tex'), () => wrote('a/b.tex')],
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
    [
      () => void hooks.compile(),
      () => choose('a', 'b.tex'),
      () => wrote('a/b.tex'),
      () => end('a/main.tex'),
    ],
    'a/b.tex',
  ],
  [
    'a file compiled by hand, also when the main file is found another way',
    [
      () => void hooks.handleCompileFile(fileIn('a', 'ch.tex')),
      () => end('a/ch.tex'),
      () => choose('a', 'main.tex'),
    ],
    'a/ch.tex',
  ],
  [
    'the main file that changed while another file compiled by hand',
    [
      () => void hooks.handleCompileFile(fileIn('a', 'ch.tex')),
      () => choose('a', 'b.tex'),
      () => wrote('a/b.tex'),
      () => end('a/ch.tex'),
    ],
    'a/b.tex',
  ],
  [
    'the main file chosen after a file was compiled by hand, and chosen back',
    [
      () => void hooks.handleCompileFile(fileIn('a', 'ch.tex')),
      () => end('a/ch.tex'),
      () => choose('a', 'b.tex'),
      () => choose('a', 'main.tex'),
    ],
    'a/main.tex',
  ],
  [
    'the main file again once it compiles after a file compiled by hand',
    [
      () => void hooks.handleCompileFile(fileIn('a', 'ch.tex')),
      () => end('a/ch.tex'),
      () => void hooks.compile(),
    ],
    'a/main.tex',
  ],
  [
    'a chapter compiled by hand as it opens, though its comment names another main file',
    [
      () => {
        workspace.openBuffer(fileIn('a', 'ch.tex'), '');
      },
      () => void hooks.handleCompileFile(fileIn('a', 'ch.tex')),
      () => end('a/ch.tex'),
    ],
    'a/ch.tex',
  ],
  [
    'the main file of the chapter opened just before the compile',
    [
      () => workspace.openBuffer(fileIn('a', 'ch.tex'), ''),
      () => void hooks.compile(),
      () => end('a/thesis.tex'),
    ],
    'a/thesis.tex',
  ],
  [
    'the main file of a chapter that closed onto its neighbour',
    [
      () => workspace.openBuffer(fileIn('a', 'other.tex'), ''),
      () => workspace.openBuffer(fileIn('a', 'ch.tex'), ''),
      () => void hooks.compile(),
      () => end('a/thesis.tex'),
      () => workspace.drop(fileIn('a', 'ch.tex')),
      () => void hooks.compile(),
      () => end('a/thesis.tex'),
    ],
    'a/thesis.tex',
  ],
  [
    'the main file of the neighbour that a chapter closed onto, once it is opened',
    [
      () => workspace.openBuffer(fileIn('a', 'other.tex'), ''),
      () => workspace.openBuffer(fileIn('a', 'ch.tex'), ''),
      () => void hooks.compile(),
      () => workspace.drop(fileIn('a', 'ch.tex')),
      () => end('a/thesis.tex'),
      () => workspace.activate(fileIn('a', 'other.tex')),
      () => void hooks.compile(),
      () => end('a/main.tex'),
    ],
    'a/main.tex',
  ],
])('the preview shows %s', async (_, steps, expected) => {
  for (const does of steps) await step(does);
  expect(shown).toBe(expected);
});

it("an agent's compile of the document on view shows like the window's own", async () => {
  expect(line()).toBe('success: compiled main.tex');
  expect(hooks.status.title).toBe('/out/a/main.tex.pdf');
  await step(() => workspace.setStatus('saved'));
  expect(line()).toBe('idle: saved');
  await step(() => start('a/main.tex'));
  expect(hooks.status).toMatchObject({ phase: 'compiling', since: NOW });
  await step(() => workspace.setStatus('save failed'));
  expect(line()).toBe('compiling: save failed');
  await step(() => end('a/main.tex', 'failed'));
  expect(line()).toBe('failure: failed: a/main.tex');
  await step(() => workspace.setRemark('not recorded'));
  expect(line()).toBe('failure: failed: a/main.tex (not recorded)');
  await step(() => workspace.setStatus('saved'));
  expect(line()).toBe('idle: saved');
  // One of another file says nothing here.
  await step(() => start('a/b.tex'));
  await step(() => end('a/b.tex'));
  expect(line()).toBe('idle: saved');
  // The main file compiled by hand stays the same document, which does not open again.
  const { view } = hooks;
  await step(() => void hooks.handleCompileFile(fileIn('a', 'main.tex')));
  expect(hooks.view).toBe(view);
});

it('Cancel stops the compiles of the document on view, whoever asked, and no other', async () => {
  await step(() => start('a/b.tex'));
  await step(() => start('a/main.tex'));
  await step(() => void hooks.compile());
  expect(open()).toEqual(['a/b.tex running', 'a/main.tex running', 'a/main.tex waiting']);
  await step(() => void hooks.cancel());
  expect(open()).toEqual(['a/b.tex running']);
  expect(line()).toBe('failure: cancelled: a/main.tex');

  // Pressed before the session has the compile.
  let go!: () => void;
  checked = new Promise((done) => (go = done));
  await step(() => void hooks.compile());
  await step(() => start('a/main.tex'));
  expect(hooks.status.phase).toBe('compiling');
  await step(() => void hooks.cancel());
  await step(go);
  expect(open()).toEqual(['a/b.tex running']);
  // Pressed once the start answered, before the window was told of the compile.
  late = [];
  await step(() => void hooks.compile());
  expect(hooks.status.phase).toBe('compiling');
  await step(() => void hooks.cancel());
  await step(() => {
    const events = late!;
    late = null;
    events.forEach(tell);
  });
  expect(open()).toEqual(['a/b.tex running']);
  // One about to start in a project that was left goes on.
  checked = new Promise((done) => (go = done));
  await step(() => void hooks.compile());
  await openProject('b');
  expect(hooks.status.phase).toBe('idle');
  await step(() => start('b/main.tex'));
  await step(() => void hooks.cancel());
  await step(go);
  expect(open()).toEqual(['a/b.tex running', 'a/main.tex running']);
  await step(() => end('a/main.tex'));
  await openProject('a');
  // And before the session was asked.
  await step(() => workspace.openBuffer(fileIn('a', 'main.tex'), 'on disk'));
  await step(() => workspace.setText(fileIn('a', 'main.tex'), 'typed'), 600);
  indexed = () => new Promise(() => {});
  await step(() => void hooks.compile());
  const asked = jobs.length;
  await step(() => void hooks.cancel(), 2000);
  expect(jobs).toHaveLength(asked);
  expect(line()).toBe('idle: compile cancelled');
});

it('the article follows the main file alone, once for each pdf', async () => {
  expect(articles).toEqual(['a/main.tex']);
  await step(() => void hooks.handleCompileFile(fileIn('a', 'ch.tex')));
  await step(() => end('a/ch.tex'));
  expect([shown, articles.length]).toEqual(['a/ch.tex', 1]);
  await step(() => start('a/main.tex'));
  await step(() => wrote('a/main.tex'));
  expect(articles).toHaveLength(1);
  await step(() => end('a/main.tex'));
  expect(articles).toEqual(['a/main.tex', 'a/main.tex']);
  await step(() => start('a/main.tex'));
  await step(() => end('a/main.tex', 'failed'));
  expect(articles).toHaveLength(2);
});

it('saves compile once they settle, and those made during a compile once more after it', async () => {
  await step(() => workspace.openBuffer(fileIn('a', 'main.tex'), ''));
  await step(() => {}, 600);
  const save = () => hooks.compileAfterSave(fileIn('a', 'main.tex'));
  await step(save, 900);
  await step(save, 900);
  expect(open()).toEqual([]);
  await step(() => {}, 200);
  expect(open()).toEqual(['a/main.tex running']);
  // The compile that runs is an agent's.
  await step(() => end('a/main.tex'));
  await step(() => start('a/main.tex'));
  await step(save, 1100);
  await step(save, 1100);
  expect(open()).toEqual(['a/main.tex running', 'a/main.tex waiting']);
  await step(() => end('a/main.tex'));
  expect(open()).toEqual(['a/main.tex running']);
  await step(() => end('a/main.tex'), 5000);
  expect(open()).toEqual([]);

  await step(save, 100);
  await step(() => workspace.drop(fileIn('a', 'main.tex')), 2000);
  expect(open()).toEqual([]);
  await step(() => workspace.openBuffer(fileIn('a', 'main.tex'), ''));
  await step(() => hooks.setAutoCompile(false));
  await step(save, 2000);
  expect(open()).toEqual([]);
});

it('a compile stays with its project, and one that nobody told of is found', async () => {
  await step(() => void hooks.compile());
  await openProject('b');
  expect([shown, line()]).toEqual([
    null,
    'idle: preview will build on first Compile (no cached output)',
  ]);
  await step(() => end('a/main.tex'));
  expect(line()).toMatch(/^idle: preview/);
  // Begun while no window heard of it.
  start('b/main.tex', 'agent', true);
  await openProject('a');
  expect(shown).toBe('a/main.tex');
  await openProject('b');
  expect(hooks.status).toMatchObject({ phase: 'compiling', since: NOW });
  end('b/main.tex', 'failed', true);
  await step(readSession);
  expect(hooks.status.phase).toBe('idle');
});

it('a file compiled by hand leaves the view when its project opens again', async () => {
  await step(() => void hooks.handleCompileFile(fileIn('a', 'ch.tex')));
  await step(() => end('a/ch.tex'));
  await openProject('b');
  await openProject('a');
  expect(shown).toBe('a/main.tex');
});

it("the warnings pop up once for the window's own compile, and are there for any", async () => {
  prechecks = [{ kind: 'not-in-bundle', name: 'nopkg.sty', path: 'main.tex', line: 3 }];
  await step(() => start('a/main.tex'));
  expect([hooks.precheck?.findings, hooks.precheckOpen]).toEqual([prechecks, false]);
  await step(() => end('a/main.tex'));
  await step(() => void hooks.compile());
  expect(hooks.precheckOpen).toBe(true);
  await step(() => hooks.closePrecheck(false));
  await step(() => end('a/main.tex'));
  await step(() => void hooks.compile());
  expect(hooks.precheckOpen).toBe(false);
  await step(() => hooks.openPrecheck());
  expect(hooks.precheckOpen).toBe(true);
  await step(() => end('a/main.tex'));
  // It stays open over the compiles that follow, while they find something.
  await step(() => start('a/main.tex'));
  expect(hooks.precheckOpen).toBe(true);
  await step(() => end('a/main.tex'));
  expect(hooks.precheckOpen).toBe(true);
  prechecks = [];
  await step(() => start('a/main.tex'));
  expect(hooks.precheckOpen).toBe(false);
  await step(() => end('a/main.tex'));
  // The window's own joins one that waits: they pop up once that runs, with the
  // answer before the event or after it.
  const biber: Finding = { kind: 'external-tool', name: 'biber', path: 'b.tex', line: 4 };
  for (const [file, slow] of [
    ['b.tex', false],
    ['c.tex', true],
  ] as const) {
    prechecks = [];
    await step(() => choose('a', file));
    await step(() => [start(`a/${file}`), start(`a/${file}`)]);
    prechecks = [biber];
    if (slow) late = [];
    await step(() => void hooks.compile());
    expect(hooks.precheckOpen).toBe(false);
    late?.splice(0).forEach((e) => channel.onmessage(e));
    late = null;
    await step(() => end(`a/${file}`));
    expect(hooks.precheckOpen).toBe(true);
  }
  // It is the panel of that file alone.
  await step(() => choose('a', 'b.tex'));
  expect([hooks.precheck?.findings, hooks.precheckOpen]).toEqual([[biber], false]);
  await step(() => choose('a', 'c.tex'));
  // A project left before the answer pops up nothing once it is open again.
  await step(() => end('a/c.tex'));
  prechecks = [{ ...biber, line: 5 }];
  let release = () => {};
  checked = new Promise((done) => (release = done));
  await step(() => hooks.closePrecheck(false));
  await step(() => void hooks.compile());
  await openProject('b');
  await step(() => release());
  await openProject('a');
  expect([hooks.precheck?.findings, hooks.precheckOpen]).toEqual([prechecks, false]);
  // Told not to, it pops up for nothing new.
  await step(() => end('a/c.tex'));
  prechecks = [{ ...biber, line: 6 }];
  await step(() => hooks.closePrecheck(true));
  await step(() => void hooks.compile());
  expect([hooks.precheck?.findings, hooks.precheckOpen]).toEqual([prechecks, false]);
});

it('without the TeX files nothing compiles until the user asks for it', async () => {
  let answer = false;
  vi.mocked(confirm).mockImplementation(async () => answer);
  await step(() => void hooks.texFiles.remove());
  expect([tex, hooks.texFiles.question]).toEqual([true, null]);
  expect(vi.mocked(confirm).mock.calls[0][0].message).toContain('3.0 GB in /tex');
  answer = true;
  await step(() => void hooks.texFiles.remove());
  expect([tex, hooks.texFiles.question?.downloadBytes]).toEqual([false, 1_506_521_641]);
  await step(() => choose('a', null));
  expect(hooks.texFiles.question).toBeNull();
  await step(() => choose('a', 'main.tex'));

  await step(() => hooks.texFiles.later());
  expect(hooks.texFiles.question).toBeNull();
  const none = /The TeX files are not on this computer. Compile downloads them.$/;
  await step(() => void hooks.warmCompile(fileIn('a', 'main.tex'), true));
  expect([open(), line()]).toEqual([[], expect.stringMatching(none)]);
  await step(() => workspace.openBuffer(fileIn('a', 'main.tex'), ''));
  await step(() => workspace.setStatus('saved'));
  await step(() => hooks.compileAfterSave(fileIn('a', 'main.tex')), 2000);
  expect([open(), line()]).toEqual([[], expect.stringMatching(none)]);
  // The Article tab has another pdf to read.
  await step(() => wrote('a/main.tex'));
  expect([articles.length, hooks.articleError]).toEqual([1, expect.stringMatching(none)]);

  await step(() => void hooks.texFiles.remove());
  await step(() => hooks.texFiles.download());
  expect([open(), hooks.texFiles.question]).toEqual([['a/main.tex running'], null]);
  await step(() => void hooks.texFiles.remove());
  expect(vi.mocked(refuse).mock.calls[0][0].message).toBe('A compile is using the TeX files.');
  await step(() => workspace.setStatus('saved'));
  await step(() => hooks.compileAfterSave(fileIn('a', 'main.tex')), 2000);
  expect([open(), line()]).toEqual([['a/main.tex running'], 'compiling: saved']);
  // An agent's compile downloads them too, and there is nothing left to ask.
  await step(() => end('a/main.tex', 'cancelled'));
  await step(() => void hooks.texFiles.remove());
  expect(hooks.texFiles.question).not.toBeNull();
  await step(() => start('a/main.tex'));
  expect(hooks.texFiles.question).toBeNull();
});

it('without a main file a compile says so, and saves say nothing', async () => {
  await step(() => choose('a', null));
  await step(() => void hooks.compile());
  expect(line()).toBe('idle: compile failed: no main file');
  await step(() => workspace.setStatus('saved'));
  await step(() => workspace.openBuffer(fileIn('a', 'notes.txt'), ''));
  await step(() => hooks.compileAfterSave(fileIn('a', 'notes.txt')), 2000);
  expect(line()).toBe('idle: saved');
});

it.each([
  ['once the index has the saved text', async () => {}, null],
  ['though the index refuses it', () => Promise.reject(new Error('no index')), 'unsaved'],
  ['though the index never answers', () => new Promise(() => {}), 'unsaved'],
])('a compile starts %s', async (_, answer, has) => {
  await step(() => workspace.openBuffer(fileIn('a', 'main.tex'), 'on disk'), 600);
  await step(() => workspace.setText(fileIn('a', 'main.tex'), 'unsaved'), 600);
  expect(laid.get('main.tex')).toBe('unsaved');
  indexed = answer;
  await step(() => workspace.setText(fileIn('a', 'main.tex'), 'saved by the compile'));
  await step(() => void hooks.compile(), 1100);
  expect(open()).toEqual(['a/main.tex running']);
  expect(laid.get('main.tex')).toBe(has);
});
