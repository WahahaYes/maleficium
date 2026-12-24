import { createElement } from 'react';
import { renderToString } from 'react-dom/server';
import { expect, it } from 'vitest';
import { useIndexOverlays } from './useIndexOverlays';
import { setProjectIndex, type ProjectIndexProvider } from '../lib/project-index';
import { relInProject, workspace } from '../lib/workspace';

it('gives the index the unsaved text before it resolves, however many ask at once', async () => {
  const laid = new Map<string, string | null>();
  const index: Partial<ProjectIndexProvider> = {
    overlay: async (_root, rel, text) => {
      // The older text takes longer than the newer one.
      await new Promise((done) => setTimeout(done, text === 'older' ? 20 : 1));
      laid.set(rel, text);
    },
  };
  setProjectIndex(index as ProjectIndexProvider);
  workspace.setProject({ root: '/p', rootId: 'p1' });
  workspace.openBuffer('/p/main.tex', 'old');
  let sync = async () => {};
  const Host = () => {
    sync = useIndexOverlays('p1', workspace.get().buffers, (p) => relInProject(workspace.get(), p));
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
});
