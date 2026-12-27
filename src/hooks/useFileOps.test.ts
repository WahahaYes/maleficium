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
import { setHistoryStore, type HistoryStore } from '../lib/history';
import { holdWrites, onSaveRefused } from '../lib/externalChange';
import type { Request } from '../lib/generated/api';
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
  const state = { selected: [] as string[], checked: [] as string[], reloads: 0 };
  const deps = (): UseFileOpsDeps => ({
    mainDoc: { rootId: 'p1', rootPath: '/p', mainRel: 'main.tex' },
    reloadTree: async () => {
      state.reloads++;
    },
    handleSelect: async (p) => {
      state.selected.push(p);
    },
    checkExternal: async (paths) => {
      state.checked.push(...paths);
    },
    ...over,
  });
  // useFileOps holds no React state, so its handlers are driven directly.
  // eslint-disable-next-line react-hooks/rules-of-hooks
  return { state, ops: () => useFileOps(deps()) };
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
  it('deletes through the service, then restores the last deleted first', async () => {
    let trash: string[] = [];
    let listing = Promise.resolve();
    vi.mocked(invoke).mockImplementation(async (_cmd, args) => {
      const { op, params } = (args as { req: Request }).req;
      if (op === 'trashList') {
        await listing;
        return { op, result: trash.map((rel) => ({ token: `token of ${rel}`, rel })) };
      }
      if (op === 'fileTrash') {
        expect(params).toEqual({ rootId: 'p1', rel: params.rel, confirm: params.rel });
        trash = [params.rel, ...trash];
        return { op, result: { token: `token of ${params.rel}` } };
      }
      expect(op).toBe('fileUndoTrash');
      const rel = trash.find((r) => 'token' in params && params.token === `token of ${r}`);
      if (!rel) throw 'no longer in the trash';
      trash = trash.filter((r) => r !== rel);
      return { op, result: rel };
    });
    const { state, ops } = harness();
    workspace.openBuffer('/p/ch/fig.tex', 'fig body');
    workspace.activate('/p/ch/fig.tex', 'preview');

    await ops().handleDelete('/p/a.tex');
    await ops().handleDelete('/p/ch/fig.tex');
    expect(said()).toBe('deleted /p/ch/fig.tex (Edit → Undo Delete restores it)');
    expect(workspace.get().buffers.has('/p/ch/fig.tex')).toBe(false);
    expect(workspace.get().active).toMatchObject({ path: '/p/main.tex', kind: 'text' });

    await ops().handleUndo();
    expect(said()).toBe('restored /p/ch/fig.tex');
    expect(trash).toEqual(['a.tex']);
    // It may be open with another text.
    expect(state.checked).toEqual(['/p/ch/fig.tex']);

    // Two at once restore two files, and one more finds nothing.
    await ops().handleDelete('/p/ch/fig.tex');
    await Promise.all([ops().handleUndo(), ops().handleUndo()]);
    expect(trash).toEqual([]);
    expect(said()).toBe('restored /p/a.tex');
    await ops().handleUndo();
    expect(said()).toBe('undo failed: nothing to undo');
    expect(state.reloads).toBe(7);

    // Once another project is open, neither this undo nor one that waits asks for the old one.
    await ops().handleDelete('/p/a.tex');
    vi.mocked(invoke).mockClear();
    let answer!: () => void;
    listing = new Promise((done) => (answer = done));
    const undos = [ops().handleUndo(), ops().handleUndo()];
    workspace.setProject({ root: '/q', rootId: 'q1', watched: true });
    answer();
    await Promise.all(undos);
    expect(invoke).toHaveBeenCalledOnce();
    expect(trash).toEqual(['a.tex']);
  });

  it('reports a failed delete and leaves the file and buffer alone', async () => {
    vi.mocked(invoke).mockRejectedValueOnce('forbidden path (outside project): gone.tex');
    const { ops } = harness();
    workspace.openBuffer('/p/gone.tex', '');

    await ops().handleDelete('/p/gone.tex');

    expect(workspace.get().buffers.has('/p/gone.tex')).toBe(true);
    expect(said()).toBe('delete failed: forbidden path (outside project): gone.tex');

    vi.mocked(invoke).mockClear();
    await ops().handleDelete('/other/a.tex');
    expect(invoke).not.toHaveBeenCalled();
    expect(said()).toBe('delete failed: not in project: /other/a.tex');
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
      return { op, result: op === 'fileTrash' ? { token: 't' } : null };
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
    const { ops } = harness();
    bindProjectRoot('p1', '/p');
    workspace.openBuffer('/p/fig.tex', 'fig body');
    workspace.edit('typed');

    await ops().handleDelete('/p/fig.tex');

    expect(invoke).toHaveBeenCalledOnce();
    expect(workspace.get().buffers.get('/p/fig.tex')).toMatchObject({ value: 'typed' });
    expect(said()).toBe('delete failed: save failed: /p/fig.tex (read-only)');
  });
});

describe('restoring a revision', () => {
  type Restore = HistoryStore['restoreRevision'];
  const oldBody = async () => new TextEncoder().encode('old body');
  /** Restores revision 3 of the open file through `store`; the unsaved text of each request. */
  async function restoring(store: Restore, typed?: string) {
    harness();
    workspace.openBuffer('/p/fig.tex', 'fig body');
    if (typed !== undefined) workspace.edit(typed);
    const restoreRevision = vi.fn(store);
    setHistoryStore({
      list: async () => ({
        revisions: [],
        retention: {
          maxRevisionsPerFile: 1,
          maxHistoryBytesPerProject: 1,
          revisions: 0,
          bytes: 0,
        },
      }),
      restoreRevision,
    });
    let hook!: ReturnType<typeof useRevisionHistory>;
    const Probe = () => {
      hook = useRevisionHistory();
      return null;
    };
    renderToString(createElement(Probe));
    // The restore waits for this turn.
    const turn = inTurn('/p/fig.tex', async () => {
      await Promise.resolve();
      if (typed !== undefined) workspace.edit(typed + ', waiting');
    });
    await Promise.all([turn, hook.restoreRevision('3')]);
    return restoreRevision.mock.calls.map(([, , , unsaved]) => unsaved);
  }
  const fig = () => workspace.get().buffers.get('/p/fig.tex');

  it('sends what is typed until its turn comes, and shows the revision', async () => {
    expect(await restoring(oldBody, 'typed')).toEqual([
      { text: 'typed, waiting', base: 'fig body' },
    ]);
    expect(fig()).toMatchObject({ value: 'old body', dirty: false, disk: 'old body' });
    expect(said()).toBe('restored fig.tex');
    expect(await restoring(oldBody)).toEqual([null]);
    expect(fig()).toMatchObject({ value: 'old body', dirty: false });
  });

  it('restores again over what is typed while the request runs', async () => {
    let typing = true;
    const store = () => {
      if (typing) workspace.edit('typed, sent');
      typing = false;
      return oldBody();
    };
    expect(await restoring(store, 'typed')).toEqual([
      { text: 'typed, waiting', base: 'fig body' },
      { text: 'typed, sent', base: 'old body' },
    ]);
    expect(fig()).toMatchObject({ value: 'old body', dirty: false });
  });

  it('keeps text that cannot be saved, and has its file looked at', async () => {
    const looked: string[] = [];
    const stop = onSaveRefused((path) => looked.push(path));
    await restoring(() => Promise.reject('read-only'), 'typed');
    expect(fig()).toMatchObject({ value: 'typed, waiting', dirty: true });
    expect(said()).toBe('fig.tex not restored: read-only');
    expect(looked).toEqual(['/p/fig.tex']);

    // While its conflict is open, nothing is asked for.
    holdWrites('/p/fig.tex', true);
    expect(await restoring(oldBody, 'typed')).toEqual([]);
    holdWrites('/p/fig.tex', false);
    stop();
    expect(fig()).toMatchObject({ value: 'typed, waiting', dirty: true });
    expect(said()).toContain('changed on disk: reload or keep your edits first');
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
