import { createElement } from 'react';
import { renderToString } from 'react-dom/server';
import { expect, it, vi } from 'vitest';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
vi.mock('./useWorkspace', () => ({
  useWorkspace: (select: (s: WorkspaceState) => unknown) => select(workspace.get()),
}));

import { invoke } from '@tauri-apps/api/core';
import { useFileSelection } from './useFileSelection';
import { useSaveFile } from './useSaveFile';
import { bindProjectRoot } from '../lib/fs-provider';
import { workspace, type WorkspaceState } from '../lib/workspace';

it('asks for a compile after a save that changed the file, and says when one failed', async () => {
  let locked = false;
  vi.mocked(invoke).mockImplementation(async () => {
    if (locked) throw 'read-only';
    return { op: 'fileSave', result: { stored: false, reason: 'unchanged' } };
  });
  bindProjectRoot('p1', '/p');
  workspace.openBuffer('/p/b.tex', 'b');
  workspace.openBuffer('/p/a.tex', 'a');
  const compileAfterSave = vi.fn();
  const refreshRevisionCount = async () => {};
  let save = async () => {};
  let select: ReturnType<typeof useFileSelection> = async () => {};
  const Host = () => {
    save = useSaveFile({ refreshRevisionCount, compileAfterSave });
    select = useFileSelection({ refreshRevisionCount, resolveMain: async () => null });
    return null;
  };
  renderToString(createElement(Host));

  await save();
  expect(compileAfterSave).not.toHaveBeenCalled();
  workspace.edit('a2');
  await save();
  expect(compileAfterSave.mock.calls).toEqual([['/p/a.tex']]);

  locked = true;
  workspace.edit('a3');
  await save();
  expect(workspace.get().status).toBe('save failed: /p/a.tex (read-only)');
  // Leaving the file says it too, over the switch.
  workspace.setStatus('');
  await select('/p/b.tex');
  expect(workspace.get()).toMatchObject({
    active: { path: '/p/b.tex' },
    status: 'save failed: /p/a.tex (read-only)',
  });
  expect(compileAfterSave).toHaveBeenCalledOnce();
});
