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

import { invoke } from '@tauri-apps/api/core';
import { message } from '@tauri-apps/plugin-dialog';
import { saveAll, useBufferManager } from './useBufferManager';
import { bindProjectRoot } from '../lib/fs-provider';
import { SAVES_MS, saveBeforeQuit } from '../lib/quit.tauri';
import { saveOpen } from '../lib/saveOpen';
import { workspace } from '../lib/workspace';

const disk = new Map<string, string>();
const locked = new Set<string>();
/** Runs as a file is written. */
let duringSave: (rel: string) => void;

beforeEach(() => {
  vi.useRealTimers();
  disk.clear();
  locked.clear();
  duringSave = () => {};
  vi.mocked(invoke).mockImplementation(async (cmd, args) => {
    if (cmd === 'close_heard') return;
    const { req } = args as { req: { op: string; params: { rel: string; text: string } } };
    if (locked.has(req.params.rel)) throw 'write failed';
    duringSave(req.params.rel);
    disk.set(req.params.rel, req.params.text);
    return { op: req.op, result: { status: 'unchanged' } };
  });
  bindProjectRoot('p1', '/p');
});

// As after a replace in open files: every one has unsaved text, d.tex shows.
const open = () => {
  for (const f of ['a', 'b', 'c', 'd']) {
    workspace.openBuffer(`/p/${f}.tex`, 'old');
    workspace.setText(`/p/${f}.tex`, `new ${f}`);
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
    workspace.setText('/p/a.tex', 'newer a');
  };
  await handleCloseBuffer('/p/a.tex');
  expect([...disk]).toEqual([['a.tex', 'newer a']]);
  await handleCloseOthers('/p/d.tex');
  expect(disk.get('b.tex')).toBe('new b');
  expect(disk.get('c.tex')).toBe('new c');
  expect(left()).toEqual(['/p/d.tex']);

  open();
  disk.clear();
  locked.add('b.tex');
  const failure = 'save failed: /p/b.tex (write failed)';
  expect(await handleCloseAll()).toBe(failure);
  expect(workspace.get().status).toBe(failure);
  expect(left()).toContain('/p/b.tex');
  expect(workspace.get().buffers.get('/p/b.tex')).toMatchObject({ value: 'new b', dirty: true });
  locked.clear();
  expect(await handleCloseAll()).toBe(null);
  expect(left()).toEqual([]);
  expect(Object.fromEntries(disk)).toEqual({
    'a.tex': 'new a',
    'b.tex': 'new b',
    'c.tex': 'new c',
    'd.tex': 'new d',
  });
});

it('two saves of one file take turns, and the second writes the newest text', async () => {
  // As the service does: a save against text the disk no longer holds is refused.
  disk.set('t.tex', 'old');
  const waiting: (() => void)[] = [];
  vi.mocked(invoke).mockImplementation(async (_cmd, args) => {
    const { text, base } = (args as { req: { params: { text: string; base: string } } }).req.params;
    await new Promise<void>((go) => waiting.push(go));
    if (disk.get('t.tex') !== base) throw 'changed on disk';
    disk.set('t.tex', text);
    return { op: 'fileSave', result: { status: 'unchanged' } };
  });
  workspace.openBuffer('/p/t.tex', 'old');
  workspace.edit('one');
  const autosave = saveOpen('/p/t.tex');
  workspace.edit('one two');
  const closed = useBufferManager().handleCloseBuffer('/p/t.tex');
  await vi.waitFor(() => expect(waiting).toHaveLength(1));
  waiting.shift()?.();
  expect(await autosave).toBe(true);
  workspace.edit('one two three');
  await vi.waitFor(() => expect(waiting).toHaveLength(1));
  waiting.shift()?.();
  await vi.waitFor(() => expect(waiting).toHaveLength(1));
  waiting.shift()?.();
  expect(await closed).toBe(null);
  expect(disk.get('t.tex')).toBe('one two three');

  // One that fails does not stop the next.
  workspace.openBuffer('/p/t.tex', 'stale');
  const refused = saveOpen('/p/t.tex');
  const next = saveOpen('/p/t.tex');
  await vi.waitFor(() => expect(waiting).toHaveLength(1));
  waiting.shift()?.();
  await expect(refused).rejects.toBe('changed on disk');
  disk.set('t.tex', 'stale');
  await vi.waitFor(() => expect(waiting).toHaveLength(1));
  waiting.shift()?.();
  expect(await next).toBe(false);
});

it('quitting saves every file and closes none, and asks when one cannot be saved', async () => {
  saveBeforeQuit(saveAll);
  /** Ask the window to close; whether it does. */
  const quit = async () => {
    const preventDefault = vi.fn();
    await page.onClose?.({ preventDefault });
    return preventDefault.mock.calls.length === 0;
  };
  const texts = () => Object.fromEntries(disk);
  const saved = { 'a.tex': 'new a', 'b.tex': 'new b', 'c.tex': 'new c', 'd.tex': 'new d' };

  open();
  workspace.openBuffer('/p/clean.tex', 'old');
  workspace.activate('/p/d.tex');
  const opened = left();
  // Typing goes on as d.tex is written, and a second request comes in.
  let again: Promise<boolean> | undefined;
  duringSave = (rel) => {
    if (rel !== 'd.tex' || again) return;
    workspace.edit('new d, and more');
    again = quit();
  };
  expect(await quit()).toBe(true);
  expect(await again).toBe(false);
  expect(texts()).toEqual({ ...saved, 'd.tex': 'new d, and more' });
  expect(left()).toEqual(opened);
  expect(message).not.toHaveBeenCalled();

  // One file that cannot be saved does not cost the others.
  disk.clear();
  locked.add('b.tex');
  for (const f of ['a', 'b', 'd']) workspace.setText(`/p/${f}.tex`, 'newest');
  const answers = [
    ['Stay', false],
    ['Cancel', false],
    ['Quit Without Saving', true],
  ] as const;
  for (const [answer, quits] of answers) {
    vi.mocked(message).mockResolvedValueOnce(answer);
    expect(await quit()).toBe(quits);
    expect(vi.mocked(message).mock.lastCall?.[0]).toContain('/p/b.tex (write failed)');
    expect(workspace.get().buffers.get('/p/b.tex')).toMatchObject({ value: 'newest', dirty: true });
  }
  expect(texts()).toEqual({ 'a.tex': 'newest', 'd.tex': 'newest' });
  expect(left()).toEqual(opened);

  // An error nobody expected asks too, each time.
  saveBeforeQuit(() => Promise.reject(new Error('broken')));
  for (const [answer, quits] of answers) {
    vi.mocked(message).mockResolvedValueOnce(answer);
    expect(await quit()).toBe(quits);
    expect(vi.mocked(message).mock.lastCall?.[0]).toContain('broken');
  }

  // Nor does a save that never ends hold the window for good.
  vi.useFakeTimers();
  saveBeforeQuit(() => new Promise(() => {}));
  vi.mocked(message).mockResolvedValueOnce('Quit Without Saving');
  const stuck = quit();
  expect(invoke).toHaveBeenLastCalledWith('close_heard');
  await vi.advanceTimersByTimeAsync(SAVES_MS);
  expect(await stuck).toBe(true);
});
