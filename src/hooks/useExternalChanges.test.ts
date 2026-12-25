import { createElement } from 'react';
import { renderToString } from 'react-dom/server';
import { expect, it, vi } from 'vitest';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
vi.mock('./useWorkspace', () => ({
  useWorkspace: (select: (s: WorkspaceState) => unknown) => select(workspace.get()),
}));

import { invoke } from '@tauri-apps/api/core';
import { useExternalChanges } from './useExternalChanges';
import { writesHeld } from '../lib/externalChange';
import {
  bindProjectRoot,
  setProviders,
  type DialogProvider,
  type FsProvider,
} from '../lib/fs-provider';
import { saveOpen } from '../lib/saveOpen';
import { openPaths, workspace, type WorkspaceState } from '../lib/workspace';

it('reloads a changed file and says while the showing one is gone, not when it cannot be read', async () => {
  const disk = new Map([['/p/ch/b.tex', 'theirs']]);
  let there = false;
  const fs: Partial<FsProvider> = {
    readText: async (path) => disk.get(path) ?? Promise.reject(new Error('cannot read')),
    stat: async () => (there ? { size: 1, isFile: true, isDirectory: false } : null),
  };
  setProviders({ fs: fs as FsProvider, dialog: {} as DialogProvider });
  let check: ReturnType<typeof useExternalChanges>['checkExternal'] = async () => {};
  const Host = () => {
    check = useExternalChanges().checkExternal;
    return null;
  };
  renderToString(createElement(Host));
  workspace.openBuffer('/p/ch/b.tex', 'old');
  workspace.openBuffer('/p/ch/a.tex', 'old');

  there = true;
  await check(['/p/ch/a.tex', '/p/ch/b.tex']);
  expect(workspace.get().buffers.get('/p/ch/b.tex')).toMatchObject({ value: 'theirs' });
  expect(workspace.get().status).toBe('ready');
  there = false;
  await check(['/p/ch/a.tex', '/p/ch/b.tex']);
  expect(workspace.get().status).toBe('deleted on disk: /p/ch/a.tex');
  there = true;
  await check(['/p/ch/a.tex']);
  expect(workspace.get().status).toBe('ready');

  // So is an image, which has no text open.
  workspace.activate('/p/fig.png', 'preview');
  there = false;
  await check(openPaths(workspace.get()));
  expect(workspace.get().status).toBe('deleted on disk: /p/fig.png');
  there = true;
  await check(openPaths(workspace.get()));
  expect(workspace.get().status).toBe('ready');

  // Another message stays, and a file whose state is unknown is not called gone.
  workspace.setStatus('compiled');
  await check(['/p/fig.png']);
  fs.stat = () => Promise.reject(new Error('no answer'));
  await check(['/p/fig.png']);
  expect(workspace.get().status).toBe('compiled');

  // The app's own save, on disk before its answer is back, is no change from outside.
  bindProjectRoot('p1', '/p');
  let answer = () => {};
  vi.mocked(invoke).mockImplementation(async (_cmd, args) => {
    const { rel, text } = (args as { req: { params: { rel: string; text: string } } }).req.params;
    disk.set(`/p/${rel}`, text);
    await new Promise<void>((resolve) => (answer = resolve));
    return { op: 'fileSave', result: { status: 'unchanged' } };
  });
  workspace.activate('/p/ch/b.tex');
  workspace.edit('mine');
  const saved = saveOpen('/p/ch/b.tex');
  workspace.edit('mine, and more');
  const checked = check(['/p/ch/b.tex']);
  await vi.waitFor(() => expect(disk.get('/p/ch/b.tex')).toBe('mine'));
  await new Promise((resolve) => setTimeout(resolve));
  answer();
  await Promise.all([saved, checked]);
  expect(writesHeld('/p/ch/b.tex')).toBe(false);
  expect(workspace.get().buffers.get('/p/ch/b.tex')).toMatchObject({
    value: 'mine, and more',
    disk: 'mine',
    dirty: true,
  });
});
