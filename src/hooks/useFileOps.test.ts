import { describe, it, expect, vi, beforeEach } from 'vitest';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

vi.mock('./useWorkspace', () => ({
  useWorkspace: (select: (s: WorkspaceState) => unknown) => select(workspace.get()),
}));

vi.mock('@tauri-apps/api/path', () => ({
  appDataDir: vi.fn(async () => '/app/data'),
  appCacheDir: vi.fn(async () => '/app/cache'),
}));

import { invoke } from '@tauri-apps/api/core';
import { createElement } from 'react';
import { renderToString } from 'react-dom/server';
import { useFileOps, type UseFileOpsDeps } from './useFileOps';
import { useRevisionHistory } from './useRevisionHistory';
import { bindProjectRoot, setProviders, type DirEntry, type FsProvider } from '../lib/fs-provider';
import { FileHistory } from '../lib/file-history';
import { setHistoryStore } from '../lib/history';
import { inTurn } from '../lib/saveOpen';
import { workspace, type WorkspaceState } from '../lib/workspace';

/** Flat in-memory filesystem: path → text. Directories are implicit. */
function memoryFs(files: Map<string, string>): FsProvider {
  const missing = (p: string) => new Error('ENOENT: ' + p);
  return {
    async readText(p) {
      const v = files.get(p);
      if (v === undefined) throw missing(p);
      return v;
    },
    async readBytes(p) {
      const v = files.get(p);
      if (v === undefined) throw missing(p);
      return new TextEncoder().encode(v);
    },
    async writeBytes(p, c) {
      files.set(p, new TextDecoder().decode(c));
    },
    async listDir(dir) {
      const out: DirEntry[] = [];
      for (const p of files.keys()) {
        if (p.startsWith(dir + '/') && !p.slice(dir.length + 1).includes('/')) {
          out.push({ name: p.slice(dir.length + 1), isDirectory: false });
        }
      }
      return out;
    },
    async rename(from, to) {
      const v = files.get(from);
      if (v === undefined) throw missing(from);
      files.delete(from);
      files.set(to, v);
    },
    async stat(p) {
      return files.has(p) ? { size: files.get(p)!.length, isDirectory: false } : null;
    },
  };
}

const noDialog = {
  openDirectory: async () => null,
  saveFile: async () => null,
  confirm: async () => false,
  refuse: async () => {},
};

/** An open project with main.tex showing, over the app workspace. */
function harness(over: Partial<UseFileOpsDeps> = {}) {
  for (const path of [...workspace.get().buffers.keys()]) workspace.drop(path);
  workspace.setProject({ root: '/p', rootId: 'p1', watched: true });
  workspace.openBuffer('/p/main.tex', 'main');
  const state = { selected: [] as string[], reloads: 0 };
  const trash = new FileHistory();
  const deps = (): UseFileOpsDeps => ({
    mainDoc: { rootId: 'p1', rootPath: '/p', mainRel: 'main.tex' },
    trash,
    reloadTree: async () => {
      state.reloads++;
    },
    handleSelect: async (p) => {
      state.selected.push(p);
    },
    ...over,
  });
  // useFileOps holds no React state, so its handlers are driven directly.
  // eslint-disable-next-line react-hooks/rules-of-hooks
  return { state, trash, ops: () => useFileOps(deps()) };
}

const said = () => workspace.get().status;

let files: Map<string, string>;

beforeEach(() => {
  files = new Map([
    ['/p/main.tex', 'main'],
    ['/p/fig.tex', 'fig body'],
  ]);
  setProviders({ fs: memoryFs(files), dialog: noDialog });
});

describe('useFileOps delete → undo', () => {
  it('deletes through the service, then restores it', async () => {
    vi.mocked(invoke)
      .mockResolvedValueOnce({ op: 'fileTrash', result: { token: 'fig.tex__fig.tex__7' } })
      .mockResolvedValueOnce({ op: 'fileUndoTrash', result: '/p/fig.tex' });
    const { state, trash, ops } = harness();
    workspace.openBuffer('/p/fig.tex', 'fig body');
    workspace.activate('/p/fig.tex', 'preview');

    await ops().handleDelete('/p/fig.tex');
    expect(said()).toBe('deleted /p/fig.tex (Edit → Undo Delete restores it)');

    expect(invoke).toHaveBeenLastCalledWith('call', {
      req: {
        op: 'fileTrash',
        params: { rootId: 'p1', rel: 'fig.tex', confirm: 'fig.tex' },
      },
    });
    const [entry] = trash.list();
    expect(entry).toMatchObject({
      originalPath: '/p/fig.tex',
      token: 'fig.tex__fig.tex__7',
    });
    expect(workspace.get().buffers.has('/p/fig.tex')).toBe(false);
    expect(workspace.get().active).toMatchObject({ path: '/p/main.tex', kind: 'text' });

    await ops().handleUndo();

    expect(invoke).toHaveBeenLastCalledWith('call', {
      req: {
        op: 'fileUndoTrash',
        params: { rootId: 'p1', token: 'fig.tex__fig.tex__7' },
      },
    });
    expect(trash.size).toBe(0);
    expect(state.reloads).toBe(2);
    expect(said()).toBe('restored /p/fig.tex');
  });

  it('reports a failed delete and leaves the file and buffer alone', async () => {
    vi.mocked(invoke).mockRejectedValueOnce('forbidden path (outside project): gone.tex');
    const { trash, ops } = harness();
    workspace.openBuffer('/p/gone.tex', '');

    await ops().handleDelete('/p/gone.tex');

    expect(trash.size).toBe(0);
    expect(workspace.get().buffers.has('/p/gone.tex')).toBe(true);
    expect(said()).toBe('delete failed: forbidden path (outside project): gone.tex');
  });

  it('saves what is typed until the file goes to the trash', async () => {
    const calls: string[] = [];
    vi.mocked(invoke).mockImplementation(async (_cmd, args) => {
      const { op, params } = (args as { req: { op: string; params: { text?: string } } }).req;
      calls.push(params.text ?? op);
      if (params.text === 'typed') {
        workspace.edit('typed, saving');
        // The delete waits for this turn.
        void inTurn('/p/fig.tex', async () => workspace.edit('typed, waiting'));
      }
      return { op, result: op === 'fileTrash' ? { token: 't' } : { status: 'unchanged' } };
    });
    const { ops } = harness();
    bindProjectRoot('p1', '/p');
    workspace.openBuffer('/p/fig.tex', 'fig body');
    workspace.edit('typed');

    await ops().handleDelete('/p/fig.tex');

    expect(calls).toEqual(['typed', 'typed, waiting', 'fileTrash']);
    expect(workspace.get().buffers.has('/p/fig.tex')).toBe(false);
  });

  it('keeps a file whose unsaved text cannot be saved', async () => {
    vi.mocked(invoke).mockReset().mockRejectedValueOnce('read-only');
    const { trash, ops } = harness();
    bindProjectRoot('p1', '/p');
    workspace.openBuffer('/p/fig.tex', 'fig body');
    workspace.edit('typed');

    await ops().handleDelete('/p/fig.tex');

    expect(invoke).toHaveBeenCalledOnce();
    expect(trash.size).toBe(0);
    expect(workspace.get().buffers.get('/p/fig.tex')).toMatchObject({ value: 'typed' });
    expect(said()).toBe('delete failed: save failed: /p/fig.tex (read-only)');
  });

  it('reports undo with an empty trash as a failure', async () => {
    const { state, ops } = harness();
    await ops().handleUndo();
    expect(said()).toBe('undo failed: nothing to undo');
    expect(state.reloads).toBe(1);
  });
});

describe('restoring a revision', () => {
  const restored = vi.fn(async () => new TextEncoder().encode('old body'));
  /** The hook over the open file with unsaved text, and the texts saved. */
  function typing(save: () => unknown) {
    harness();
    bindProjectRoot('p1', '/p');
    workspace.openBuffer('/p/fig.tex', 'fig body');
    workspace.edit('typed');
    restored.mockClear();
    setHistoryStore({
      list: async () => ({
        revisions: [],
        retention: {
          maxRevisionsPerFile: 1,
          maxHistoryBytesPerProject: 1,
          minRevisionsKeptPerFile: 1,
          snapshotMaxFileBytes: 1,
          revisions: 0,
          bytes: 0,
        },
      }),
      restoreRevision: restored,
    });
    vi.mocked(invoke)
      .mockReset()
      .mockImplementation(async () => save());
    let hook!: ReturnType<typeof useRevisionHistory>;
    const Probe = () => {
      hook = useRevisionHistory();
      return null;
    };
    renderToString(createElement(Probe));
    return hook;
  }
  const fig = () => workspace.get().buffers.get('/p/fig.tex')?.value;

  it('saves what is typed first, so history keeps it', async () => {
    const order: string[] = [];
    restored.mockImplementationOnce(async () => {
      order.push('restore');
      return new TextEncoder().encode('old body');
    });
    const hook = typing(() => {
      order.push('save');
      return { op: 'fileSave', result: { status: 'recorded' } };
    });
    await hook.restoreRevision('3');
    expect(order).toEqual(['save', 'restore']);
    expect(fig()).toBe('old body');
    expect(said()).toBe('restored fig.tex');
  });

  it('restores nothing over text that cannot be saved', async () => {
    const hook = typing(() => Promise.reject('read-only'));
    await hook.restoreRevision('3');
    expect(restored).not.toHaveBeenCalled();
    expect(fig()).toBe('typed');
    expect(said()).toBe('fig.tex not restored: save failed: /p/fig.tex (read-only)');
  });
});

describe('useFileOps create and rename', () => {
  it('creates an empty file and opens it', async () => {
    const { state, ops } = harness();

    await ops().handleCreate('/p', 'intro.tex');

    expect(files.get('/p/intro.tex')).toBe('');
    expect(state.selected).toEqual(['/p/intro.tex']);
  });

  it('renames the open file: disk, buffer key and active file all follow', async () => {
    const { ops } = harness();
    workspace.edit('main edited');
    const buf = workspace.get().buffers.get('/p/main.tex');

    await ops().handleRename('/p/main.tex', 'paper.tex');

    expect(files.has('/p/main.tex')).toBe(false);
    expect(files.get('/p/paper.tex')).toBe('main');
    expect(workspace.get().buffers.get('/p/paper.tex')).toBe(buf);
    expect(workspace.get().buffers.has('/p/main.tex')).toBe(false);
    expect(workspace.get().active?.path).toBe('/p/paper.tex');
  });

  it('rejects an empty rename without touching disk', async () => {
    const { ops } = harness();
    await ops().handleRename('/p/fig.tex', '   ');
    expect(files.get('/p/fig.tex')).toBe('fig body');
    expect(said()).toMatch(/^rename failed: /);
  });
});

describe('useFileOps clean', () => {
  it('asks the backend to clean the main file by root id, never naming the outdir', async () => {
    vi.mocked(invoke).mockResolvedValueOnce({ op: 'outputsClean', result: 3 });
    const { ops } = harness();

    await ops().handleClean();

    expect(invoke).toHaveBeenLastCalledWith('call', {
      req: { op: 'outputsClean', params: { rootId: 'p1', mainRel: 'main.tex' } },
    });
    expect(said()).toBe('Cleaned main.tex (3 files)');
  });

  it('says so when there is nothing to clean', async () => {
    vi.mocked(invoke).mockResolvedValueOnce({ op: 'outputsClean', result: 0 });
    const { ops } = harness();

    await ops().handleClean();

    expect(said()).toBe('Clean: already clean');
  });

  it('cleans nothing without a main file, whatever shows', async () => {
    vi.mocked(invoke).mockClear();
    const { ops } = harness({ mainDoc: null });
    await ops().handleClean();
    expect(invoke).not.toHaveBeenCalled();
    expect(said()).toBe('Clean: nothing to clean (no main file)');
  });

  it('reports a backend refusal', async () => {
    vi.mocked(invoke).mockRejectedValueOnce('forbidden path (outside project): main.tex');
    const { ops } = harness();
    await ops().handleClean();
    expect(said()).toMatch(/^Clean failed: forbidden path/);
  });
});
