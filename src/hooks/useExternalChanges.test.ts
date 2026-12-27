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
import type { Request } from '../lib/generated/api';
import { fileIn, relOf } from '../lib/projectFile';
import { saveOpen } from '../lib/saveOpen';
import { openPaths, workspace, type WorkspaceState } from '../lib/workspace';

it('reloads a changed file and says while the showing one is gone, not when it cannot be read', async () => {
  const [a, b, fig] = ['ch/a.tex', 'ch/b.tex', 'fig.png'].map((rel) => fileIn('p1', rel));
  const disk = new Map([[relOf(b), 'theirs']]);
  let there: boolean | null = false;
  let answer = () => {};
  vi.mocked(invoke).mockImplementation(async (_cmd, args) => {
    const { op, params } = (args as { req: Request }).req;
    if (op === 'fileStat') {
      if (there === null) throw 'no answer';
      return { op, result: there ? { size: 1, mtimeMs: 1, isDir: false } : null };
    }
    if (op === 'fileRead') {
      if (!disk.has(params.rel)) throw 'cannot read';
      return { op, result: disk.get(params.rel) };
    }
    if (op !== 'fileSave') throw new Error(op);
    disk.set(params.rel, params.text);
    await new Promise<void>((resolve) => (answer = resolve));
    return { op, result: null };
  });
  let check: ReturnType<typeof useExternalChanges>['checkExternal'] = async () => {};
  const Host = () => {
    check = useExternalChanges().checkExternal;
    return null;
  };
  renderToString(createElement(Host));
  workspace.openBuffer(b, 'old');
  workspace.openBuffer(a, 'old');

  there = true;
  await check([a, b]);
  expect(workspace.get().buffers.get(b)).toMatchObject({ value: 'theirs' });
  expect(workspace.get().status).toBe('ready');
  there = false;
  await check([a, b]);
  expect(workspace.get().status).toBe('deleted on disk: ch/a.tex');
  there = true;
  await check([a]);
  expect(workspace.get().status).toBe('ready');

  // So is an image, which has no text open.
  workspace.activate(fig, 'preview');
  there = false;
  await check(openPaths(workspace.get()));
  expect(workspace.get().status).toBe('deleted on disk: fig.png');
  there = true;
  await check(openPaths(workspace.get()));
  expect(workspace.get().status).toBe('ready');

  // Another message stays, and a file whose state is unknown is not called gone.
  workspace.setStatus('compiled');
  await check([fig]);
  there = null;
  await check([fig]);
  expect(workspace.get().status).toBe('compiled');

  // The app's own save, on disk before its answer is back, is no change from outside.
  workspace.activate(b);
  workspace.edit('mine');
  const saved = saveOpen(b);
  workspace.edit('mine, and more');
  const checked = check([b]);
  await vi.waitFor(() => expect(disk.get(relOf(b))).toBe('mine'));
  await new Promise((resolve) => setTimeout(resolve));
  answer();
  await Promise.all([saved, checked]);
  expect(writesHeld(b)).toBe(false);
  expect(workspace.get().buffers.get(b)).toMatchObject({
    value: 'mine, and more',
    disk: 'mine',
    dirty: true,
  });
});
