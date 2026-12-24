import { createElement } from 'react';
import { renderToString } from 'react-dom/server';
import { expect, it, vi } from 'vitest';

vi.mock('./useWorkspace', () => ({
  useWorkspace: (select: (s: WorkspaceState) => unknown) => select(workspace.get()),
}));

import { useExternalChanges } from './useExternalChanges';
import { setProviders, type DialogProvider, type FsProvider } from '../lib/fs-provider';
import { workspace, type WorkspaceState } from '../lib/workspace';

it('reloads a changed file and says when the showing one is gone, not when it cannot be read', async () => {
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
});
