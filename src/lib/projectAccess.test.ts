import { describe, it, expect, vi, beforeEach } from 'vitest';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

import { invoke } from '@tauri-apps/api/core';
import { openProjectRoot } from './projectAccess';
import { clearProjectRoots, lookupProjectRoot } from './fs-provider';

beforeEach(() => {
  clearProjectRoots();
});

describe('openProjectRoot', () => {
  it('carries the backend root id with the canonical path', async () => {
    vi.mocked(invoke).mockResolvedValueOnce({
      op: 'projectOpen',
      result: { path: '/home/u/paper', rootId: '1a2b3c4d', main: null },
    });
    expect(await openProjectRoot('/home/u/paper/')).toEqual({
      ok: true,
      path: '/home/u/paper',
      rootId: '1a2b3c4d',
      error: null,
    });
    expect(invoke).toHaveBeenCalledWith('core_request', {
      req: { op: 'projectOpen', params: { path: '/home/u/paper/' } },
    });
  });

  it('maps a refusal to ok:false without throwing', async () => {
    vi.mocked(invoke).mockRejectedValueOnce('forbidden path (not absolute): x');
    expect(await openProjectRoot('x')).toEqual({
      ok: false,
      path: null,
      rootId: null,
      error: 'forbidden path (not absolute): x',
    });
    expect(lookupProjectRoot('/home/u/paper/main.tex')).toBeNull();
  });

  it('binds the opened root for the desktop file seam', async () => {
    vi.mocked(invoke).mockResolvedValueOnce({
      op: 'projectOpen',
      result: { path: '/home/u/paper', rootId: '1a2b3c4d', main: null },
    });
    await openProjectRoot('/home/u/paper/');
    expect(lookupProjectRoot('/home/u/paper/main.tex')).toEqual({
      rootId: '1a2b3c4d',
      rel: 'main.tex',
    });
  });
});
