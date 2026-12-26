import { describe, it, expect, vi, beforeEach } from 'vitest';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

import { invoke } from '@tauri-apps/api/core';
import { openProjectRoot, projectWatch } from './projectAccess';
import { clearProjectRoots, lookupProjectRoot } from './fs-provider';

beforeEach(() => {
  clearProjectRoots();
});

describe('openProjectRoot', () => {
  it('carries what the session says of the project', async () => {
    const main = { rel: 'main.tex', source: 'scan', candidates: [], rev: 1 };
    vi.mocked(invoke).mockResolvedValueOnce({
      op: 'projectOpen',
      result: {
        path: '/home/u/paper',
        rootId: '1a2b3c4d',
        main,
        watch: { state: 'watching' },
      },
    });
    expect(await openProjectRoot('/home/u/paper/')).toEqual({
      ok: true,
      path: '/home/u/paper',
      rootId: '1a2b3c4d',
      main,
      watch: { state: 'watching' },
      error: null,
    });
    expect(invoke).toHaveBeenCalledWith('call', {
      req: { op: 'projectOpen', params: { path: '/home/u/paper/' } },
    });
  });

  it('says whether the project is watched now', async () => {
    const watch = { state: 'unavailable', reason: 'moved' };
    const result = { projects: [{ rootId: '1a2b3c4d', watch }] };
    vi.mocked(invoke).mockResolvedValue({ op: 'sessionInfo', result });
    expect(await projectWatch('1a2b3c4d')).toEqual(watch);
    expect(await projectWatch('other')).toBeNull();
    vi.mocked(invoke).mockRejectedValueOnce('gone');
    expect(await projectWatch('1a2b3c4d')).toBeNull();
  });

  it('maps a refusal to ok:false without throwing', async () => {
    vi.mocked(invoke).mockRejectedValueOnce('forbidden path (not absolute): x');
    expect(await openProjectRoot('x')).toEqual({
      ok: false,
      path: null,
      rootId: null,
      main: null,
      watch: null,
      error: 'forbidden path (not absolute): x',
    });
    expect(lookupProjectRoot('/home/u/paper/main.tex')).toBeNull();
  });

  it('binds the opened root for the desktop file seam', async () => {
    vi.mocked(invoke).mockResolvedValueOnce({
      op: 'projectOpen',
      result: {
        path: '/home/u/paper',
        rootId: '1a2b3c4d',
        main: null,
        watch: { state: 'watching' },
      },
    });
    await openProjectRoot('/home/u/paper/');
    expect(lookupProjectRoot('/home/u/paper/main.tex')).toEqual({
      rootId: '1a2b3c4d',
      rel: 'main.tex',
    });
  });
});
