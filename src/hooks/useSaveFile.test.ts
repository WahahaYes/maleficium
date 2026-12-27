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
import { fileIn } from '../lib/projectFile';
import { workspace, type WorkspaceState } from '../lib/workspace';

it('asks for a compile after a save that changed the file, and says when one failed', async () => {
  let locked = false;
  vi.mocked(invoke).mockImplementation(async () => {
    if (locked) throw 'read-only';
    return { op: 'fileSave', result: null };
  });
  workspace.setProject({ root: '/p', rootId: 'p1', watched: true });
  workspace.openBuffer(fileIn('p1', 'b.tex'), 'b');
  workspace.openBuffer(fileIn('p1', 'a.tex'), 'a');
  const compileAfterSave = vi.fn();
  const refreshRevisionCount = async () => {};
  let save = async () => {};
  let select: ReturnType<typeof useFileSelection> = async () => {};
  const Host = () => {
    save = useSaveFile({ refreshRevisionCount, compileAfterSave });
    select = useFileSelection({ refreshRevisionCount });
    return null;
  };
  renderToString(createElement(Host));

  await save();
  expect(compileAfterSave).not.toHaveBeenCalled();
  workspace.edit('a2');
  await save();
  expect(compileAfterSave.mock.calls).toEqual([[fileIn('p1', 'a.tex')]]);

  locked = true;
  workspace.edit('a3');
  await save();
  expect(workspace.get().status).toBe('save failed: a.tex (read-only)');
  // Leaving the file says it too, over the switch.
  workspace.setStatus('');
  await select(fileIn('p1', 'b.tex'));
  expect(workspace.get()).toMatchObject({
    active: { path: fileIn('p1', 'b.tex') },
    status: 'save failed: a.tex (read-only)',
  });
  expect(compileAfterSave).toHaveBeenCalledOnce();
});
