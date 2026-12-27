import { createElement } from 'react';
import { renderToString } from 'react-dom/server';
import { expect, it, vi } from 'vitest';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

import { invoke } from '@tauri-apps/api/core';
import { useBufferSync } from './useBufferSync';
import type { BufferSyncParams } from '../lib/generated/api';
import { relInProject, workspace } from '../lib/workspace';

it('gives the index the unsaved text of the open project before it resolves', async () => {
  const laid = new Map<string, string | null>();
  vi.mocked(invoke).mockImplementation(async (_cmd, args) => {
    const { rel, text } = (args as { req: { params: BufferSyncParams } }).req.params;
    // The older text takes longer than the newer one.
    await new Promise((done) => setTimeout(done, text === 'older' ? 20 : 1));
    laid.set(rel, text);
    return { op: 'bufferSync', result: null };
  });
  workspace.setProject({ root: '/p', rootId: 'p1', watched: true });
  workspace.openBuffer('/p/main.tex', 'old');
  let sync: ReturnType<typeof useBufferSync> = async () => {};
  const Host = () => {
    sync = useBufferSync('p1', workspace.get().buffers, (p) => relInProject(workspace.get(), p));
    return null;
  };
  renderToString(createElement(Host));

  await sync();
  expect(laid.size).toBe(0);
  workspace.setText('/p/main.tex', 'older');
  void sync();
  workspace.setText('/p/main.tex', 'new');
  await sync();
  expect(laid.get('main.tex')).toBe('new');
  workspace.reload('/p/main.tex', 'saved');
  await sync();
  expect(laid.get('main.tex')).toBeNull();

  workspace.setText('/p/main.tex', 'late');
  await sync();
  laid.clear();
  await sync();
  expect(laid.size).toBe(0);
  await sync(true);
  expect(laid.get('main.tex')).toBe('late');
  // A switch waits for the text on its way, and no more goes to the old project.
  workspace.setText('/p/main.tex', 'older');
  void sync();
  workspace.setProject({ root: '/q', rootId: 'q1', watched: true });
  workspace.setText('/p/main.tex', 'after');
  await sync();
  expect(laid.get('main.tex')).toBe('older');
});
