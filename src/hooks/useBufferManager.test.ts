import { expect, it, vi } from 'vitest';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

import { invoke } from '@tauri-apps/api/core';
import { useBufferManager } from './useBufferManager';
import { bindProjectRoot } from '../lib/fs-provider';
import { workspace } from '../lib/workspace';

it('closing writes the unsaved text of every file, showing or not, and keeps one that cannot be saved', async () => {
  const disk = new Map<string, string>();
  const locked = new Set<string>();
  vi.mocked(invoke).mockImplementation(async (_cmd, args) => {
    const { req } = args as { req: { op: string; params: { rel: string; text: string } } };
    if (locked.has(req.params.rel)) throw 'write failed';
    disk.set(req.params.rel, req.params.text);
    return { op: req.op, result: { status: 'unchanged' } };
  });
  bindProjectRoot('p1', '/p');
  // As after a replace in open files: every one has unsaved text, d.tex shows.
  const open = () => {
    for (const f of ['a', 'b', 'c', 'd']) {
      workspace.openBuffer(`/p/${f}.tex`, 'old');
      workspace.setText(`/p/${f}.tex`, `new ${f}`);
    }
  };
  const left = () => [...workspace.get().buffers.keys()];
  // It holds no React state, so its handlers are driven directly.
  const { handleCloseBuffer, handleCloseOthers, handleCloseAll } = useBufferManager();

  open();
  await handleCloseBuffer('/p/a.tex');
  expect([...disk]).toEqual([['a.tex', 'new a']]);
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
