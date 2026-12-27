import { createElement } from 'react';
import { renderToString } from 'react-dom/server';
import { beforeEach, expect, it, vi } from 'vitest';

type CloseHandler = (event: { preventDefault: () => void }) => Promise<void>;
const page = vi.hoisted(() => ({ onClose: null as CloseHandler | null }));
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/window', () => ({
  getCurrentWindow: () => ({
    onCloseRequested: async (handler: CloseHandler) => {
      page.onClose = handler;
    },
  }),
}));
vi.mock('@tauri-apps/plugin-dialog', () => ({ message: vi.fn() }));
vi.mock('./useWorkspace', () => ({
  useWorkspace: (select: (s: WorkspaceState) => unknown) => select(workspace.get()),
}));

import { invoke } from '@tauri-apps/api/core';
import { message } from '@tauri-apps/plugin-dialog';
import { saveAll, useBufferManager } from './useBufferManager';
import { useFileOps } from './useFileOps';
import { useProjectReplace } from './useProjectReplace';
import { fileIn, type ProjectFile } from '../lib/projectFile';
import { quit, restart, SAVES_MS, saveBeforeClose } from '../lib/quit.tauri';
import type { FileSaveParams } from '../lib/generated/api';
import { saveOpen } from '../lib/saveOpen';
import { workspace, type WorkspaceState } from '../lib/workspace';

/** The file `rel` of the project p1. */
const p = (rel: string) => fileIn('p1', rel);

const disk = new Map<string, string>();
/** The text that each save took the disk to hold. */
const bases = new Map<string, string>();
const locked = new Set<string>();
/** Runs as a file is written. */
let duringSave: (rel: string) => void;

beforeEach(() => {
  vi.useRealTimers();
  disk.clear();
  locked.clear();
  duringSave = () => {};
  vi.mocked(invoke).mockImplementation(async (cmd, args) => {
    if (cmd === 'close_heard' || cmd === 'close_kept') return;
    if (cmd === 'quit' || cmd === 'restart') {
      // The app asks the window to close.
      await page.onClose?.({ preventDefault: () => {} });
      return;
    }
    const { req } = args as {
      req: { op: string; params: { rel: string; text: string; base: string } };
    };
    if (req.op === 'fileRead') {
      if (req.params.rel === 'deleted.tex') throw 'not found';
      return { op: req.op, result: 'on disk' };
    }
    if (locked.has(req.params.rel)) throw 'write failed';
    duringSave(req.params.rel);
    disk.set(req.params.rel, req.params.text);
    bases.set(req.params.rel, req.params.base);
    return { op: req.op, result: null };
  });
});

// As after a replace in open files: every one has unsaved text, d.tex shows.
const open = () => {
  for (const f of ['a', 'b', 'c', 'd']) {
    workspace.openBuffer(p(`${f}.tex`), 'old');
    workspace.setText(p(`${f}.tex`), `new ${f}`);
  }
};
const left = () => [...workspace.get().buffers.keys()];

it('closing writes the unsaved text of every file, showing or not, and keeps one that cannot be saved', async () => {
  // It holds no React state, so its handlers are driven directly.
  const { handleCloseBuffer, handleCloseOthers, handleCloseAll } = useBufferManager();

  open();
  // Typed while the file is written: that is written too.
  duringSave = () => {
    duringSave = () => {};
    workspace.setText(p('a.tex'), 'newer a');
  };
  await handleCloseBuffer(p('a.tex'));
  expect([...disk]).toEqual([['a.tex', 'newer a']]);
  await handleCloseOthers(p('d.tex'));
  expect(disk.get('b.tex')).toBe('new b');
  expect(disk.get('c.tex')).toBe('new c');
  expect(left()).toEqual([p('d.tex')]);

  open();
  // Opened, or given another name, while the others are saved: both stay.
  duringSave = () => {
    duringSave = () => {};
    workspace.openBuffer(p('e.tex'), 'on disk');
    workspace.rename(p('d.tex'), p('f.tex'));
  };
  await handleCloseOthers(p('d.tex'));
  expect(left().sort()).toEqual([p('e.tex'), p('f.tex')]);
  await handleCloseAll();

  open();
  disk.clear();
  locked.add('b.tex');
  const failure = 'save failed: b.tex (write failed)';
  expect(await handleCloseAll()).toBe(failure);
  expect(workspace.get().status).toBe(failure);
  expect(left()).toContain(p('b.tex'));
  expect(workspace.get().buffers.get(p('b.tex'))).toMatchObject({ value: 'new b', dirty: true });
  locked.clear();
  // Opened while the others are saved: that closes too.
  duringSave = () => workspace.openBuffer(p('e.tex'), 'on disk');
  expect(await handleCloseAll()).toBe(null);
  expect(left()).toEqual([]);
  expect(Object.fromEntries(disk)).toEqual({
    'a.tex': 'new a',
    'b.tex': 'new b',
    'c.tex': 'new c',
    'd.tex': 'new d',
  });
});

it('two saves of one file take turns, and the second writes the newest text, to its own project', async () => {
  // As the service does: a save against text the disk no longer holds is refused.
  const main = p('main.tex');
  disk.set(main, 'old');
  const waiting: (() => void)[] = [];
  vi.mocked(invoke).mockImplementation(async (_cmd, args) => {
    const { rootId, rel, text, base } = (args as { req: { params: FileSaveParams } }).req.params;
    const file = fileIn(rootId, rel);
    await new Promise<void>((go) => waiting.push(go));
    if (disk.get(file) !== base) throw 'changed on disk';
    disk.set(file, text);
    return { op: 'fileSave', result: null };
  });
  workspace.openBuffer(main, 'old');
  workspace.edit('one');
  const autosave = saveOpen(main);
  workspace.edit('one two');
  const closed = useBufferManager().handleCloseBuffer(main);
  await vi.waitFor(() => expect(waiting).toHaveLength(1));
  waiting.shift()?.();
  expect(await autosave).toBe(true);
  workspace.edit('one two three');
  await vi.waitFor(() => expect(waiting).toHaveLength(1));
  waiting.shift()?.();
  await vi.waitFor(() => expect(waiting).toHaveLength(1));
  waiting.shift()?.();
  expect(await closed).toBe(null);
  expect(disk.get(main)).toBe('one two three');

  // One that fails does not stop the next.
  workspace.openBuffer(main, 'stale');
  const refused = saveOpen(main);
  const next = saveOpen(main);
  await vi.waitFor(() => expect(waiting).toHaveLength(1));
  waiting.shift()?.();
  await expect(refused).rejects.toBe('changed on disk');
  disk.set(main, 'stale');
  await vi.waitFor(() => expect(waiting).toHaveLength(1));
  waiting.shift()?.();
  expect(await next).toBe(false);

  // Nor does one that waits while a project with a file of the same name opens go there.
  workspace.setProject({ root: '/p', rootId: 'p1', watched: true });
  workspace.activate(main);
  workspace.edit('one');
  const [first, second] = [saveOpen(main), saveOpen(main)];
  await vi.waitFor(() => expect(waiting).toHaveLength(1));
  workspace.edit('one two');
  workspace.setProject({ root: '/q', rootId: 'q1', watched: true });
  const other = fileIn('q1', 'main.tex');
  disk.set(other, 'other');
  workspace.openBuffer(other, 'other');
  workspace.edit('other, typed');
  waiting.shift()?.();
  await first;
  await vi.waitFor(() => expect(waiting).toHaveLength(1));
  waiting.shift()?.();
  await second;
  expect(Object.fromEntries(disk)).toEqual({ [main]: 'one two', [other]: 'other' });
  expect(workspace.get().buffers.get(main)).toMatchObject({ dirty: false });
  expect(workspace.get().buffers.get(other)).toMatchObject({ value: 'other, typed', dirty: true });
  workspace.drop(other);
  workspace.drop(main);
});

it('closing the window, quitting and restarting save every file and close none, and ask when one cannot be saved', async () => {
  saveBeforeClose(saveAll);
  /** Ask the window to close; whether it does. */
  const close = async () => {
    const preventDefault = vi.fn();
    await page.onClose?.({ preventDefault });
    return preventDefault.mock.calls.length === 0;
  };
  const kept = () => vi.mocked(invoke).mock.calls.some(([cmd]) => cmd === 'close_kept');
  const texts = () => Object.fromEntries(disk);
  const saved = { 'a.tex': 'new a', 'b.tex': 'new b', 'c.tex': 'new c', 'd.tex': 'new d' };

  open();
  workspace.openBuffer(p('clean.tex'), 'old');
  workspace.activate(p('d.tex'));
  const opened = left();
  // Typing goes on as d.tex is written, and a second request comes in.
  let again: Promise<boolean> | undefined;
  duringSave = (rel) => {
    if (rel !== 'd.tex' || again) return;
    workspace.edit('new d, and more');
    again = close();
  };
  expect(await close()).toBe(true);
  expect(await again).toBe(false);
  expect(kept()).toBe(false);
  expect(texts()).toEqual({ ...saved, 'd.tex': 'new d, and more' });
  expect(left()).toEqual(opened);
  expect(message).not.toHaveBeenCalled();

  // One file that cannot be saved does not cost the others.
  disk.clear();
  locked.add('b.tex');
  for (const f of ['a', 'b', 'd']) workspace.setText(p(`${f}.tex`), 'newest');
  const answers = [
    ['Stay', false],
    ['Cancel', false],
    ['Close Without Saving', true],
  ] as const;
  for (const [answer, closes] of answers) {
    for (const ask of [close, quit, restart]) {
      vi.mocked(invoke).mockClear();
      vi.mocked(message).mockClear().mockResolvedValueOnce(answer);
      await ask();
      expect(message).toHaveBeenCalledOnce();
      expect(vi.mocked(message).mock.lastCall?.[0]).toContain('b.tex (write failed)');
      expect(kept()).toBe(!closes);
    }
    expect(workspace.get().buffers.get(p('b.tex'))).toMatchObject({ value: 'newest', dirty: true });
  }
  expect(texts()).toEqual({ 'a.tex': 'newest', 'd.tex': 'newest' });
  // With nothing in the way it restarts at once, the text on disk.
  locked.clear();
  vi.mocked(message).mockClear();
  vi.mocked(invoke).mockClear();
  await restart();
  expect(kept()).toBe(false);
  expect(texts()).toEqual({ 'a.tex': 'newest', 'b.tex': 'newest', 'd.tex': 'newest' });
  expect(message).not.toHaveBeenCalled();
  expect(left()).toEqual(opened);

  // An error nobody expected asks too, each time.
  saveBeforeClose(() => Promise.reject(new Error('broken')));
  for (const [answer, closes] of answers) {
    vi.mocked(message).mockResolvedValueOnce(answer);
    expect(await close()).toBe(closes);
    expect(vi.mocked(message).mock.lastCall?.[0]).toContain('broken');
  }

  // Nor does a save that never ends hold the window for good.
  vi.useFakeTimers();
  saveBeforeClose(() => new Promise(() => {}));
  vi.mocked(message).mockResolvedValueOnce('Close Without Saving');
  const stuck = close();
  expect(invoke).toHaveBeenLastCalledWith('close_heard');
  await vi.advanceTimersByTimeAsync(SAVES_MS);
  expect(await stuck).toBe(true);
});

it('quitting waits for a running replace, rename and delete', async () => {
  saveBeforeClose(saveAll);
  workspace.setProject({ root: '/p', rootId: 'p1', watched: true });
  for (const path of left()) workspace.drop(path);
  /** Runs `change`, quits while the service has not answered it, then has it answer. */
  const quitDuring = async (
    change: () => Promise<unknown>,
    op: string,
    result: unknown,
    during = () => {},
  ) => {
    let answer = () => {};
    const save = vi.mocked(invoke).getMockImplementation();
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      if ((args as { req?: { op: string } } | undefined)?.req?.op !== op) return save?.(cmd, args);
      await new Promise<void>((resolve) => (answer = resolve));
      return { op, result };
    });
    const changed = change();
    let quits = false;
    const quit = page.onClose?.({ preventDefault: vi.fn() }).then(() => (quits = true));
    await new Promise((resolve) => setTimeout(resolve));
    expect(quits).toBe(false);
    during();
    answer();
    await quit;
    vi.mocked(invoke).mockImplementation(save!);
    await changed;
  };

  let replace: ReturnType<typeof useProjectReplace>['runApply'];
  const checked = vi.fn(async () => {});
  const Host = () => {
    const deps = { mainFile: null, syncOverlays: async () => {}, checkExternal: checked };
    replace = useProjectReplace(deps).runApply;
    return null;
  };
  renderToString(createElement(Host));
  for (const f of ['a', 'other', 'gone']) workspace.openBuffer(p(`${f}.tex`), 'old');
  workspace.setText(p('other.tex'), 'typed');
  const edits = ['a', 'gone', 'deleted'].map((f) => ({ rel: `${f}.tex`, text: 'replaced' }));
  const result = { batch: 'b', replacements: 4, written: ['closed.tex'], edits };
  await quitDuring(
    () => replace('t'),
    'replaceApply',
    result,
    () => {
      // What is unsaved does not wait for the replace.
      expect(disk.get('other.tex')).toBe('typed');
      // As when the buffer cap closes one; the replace left it to the window.
      workspace.drop(p('gone.tex'));
    },
  );
  expect(disk.get('a.tex')).toBe('replaced');
  expect(disk.get('gone.tex')).toBe('replaced');
  expect(bases.get('gone.tex')).toBe('on disk');
  expect(disk.has('deleted.tex')).toBe(false);
  expect(checked).toHaveBeenCalledWith([p('closed.tex')]);

  // It holds no React state, so its handlers are driven directly.
  const ops = useFileOps({
    mainFile: null,
    reloadTree: async () => {},
    handleSelect: async () => {},
    checkExternal: async () => {},
  });
  /** Has an autosave of `path` come while `change` runs. */
  const autosaved = (path: ProjectFile, change: Promise<void>) =>
    Promise.all([change, saveOpen(path)]);
  disk.clear();
  workspace.setText(p('a.tex'), 'typed');
  const rename = () => autosaved(p('a.tex'), ops.handleRename(p('a.tex'), 'b.tex'));
  let closed: Promise<string | null> | undefined;
  await quitDuring(rename, 'fileRename', null, () => {
    closed = useBufferManager().handleCloseAll();
  });
  expect(await closed).toBe(null);
  expect(left()).toEqual([]);
  expect([...disk]).toEqual([['b.tex', 'typed']]);

  disk.clear();
  workspace.openBuffer(p('b.tex'), 'typed');
  workspace.setText(p('b.tex'), 'typed again');
  const remove = () => autosaved(p('b.tex'), ops.handleDelete(p('b.tex')));
  await quitDuring(remove, 'fileTrash', { token: 't' }, () => {
    // Undo Delete brings it back.
    expect([...disk]).toEqual([['b.tex', 'typed again']]);
    disk.clear();
  });
  expect([...disk]).toEqual([]);
});
