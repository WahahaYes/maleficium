import { describe, it, expect, vi } from 'vitest';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

import { invoke } from '@tauri-apps/api/core';
import { fileIn } from './projectFile';
import {
  forward_sync,
  inverse_sync,
  syncAvailable,
  shouldTurnPage,
  isCrossFileHit,
} from './synctex';

const main = fileIn('r1', 'main.tex');

describe('syncAvailable', () => {
  it('needs a pdf', () => {
    expect(syncAvailable(null, false)).toBe(false);
    expect(syncAvailable(main, false)).toBe(true);
  });
  it('is off while compiling', () => {
    expect(syncAvailable(main, true)).toBe(false);
  });
});

describe('shouldTurnPage', () => {
  it('moves only on a different page', () => {
    expect(shouldTurnPage(3, 1)).toBe(true);
    expect(shouldTurnPage(1, 1)).toBe(false);
    expect(shouldTurnPage(null, 1)).toBe(false);
  });
});

describe('isCrossFileHit', () => {
  it('detects a hit in another file', () => {
    expect(isCrossFileHit(fileIn('r1', 'ch/b.tex'), main)).toBe(true);
  });
  it('treats null or the open file as same-file', () => {
    expect(isCrossFileHit(null, main)).toBe(false);
    expect(isCrossFileHit(main, main)).toBe(false);
  });
});

describe('synctex IPC', () => {
  it('forward speaks root id and relative paths', async () => {
    vi.mocked(invoke).mockResolvedValueOnce({ op: 'syncForward', result: { page: 4 } });
    expect(await forward_sync(main, fileIn('r1', 'ch/a.tex'), 12)).toEqual({
      ok: true,
      page: 4,
      error: null,
    });
    expect(invoke).toHaveBeenLastCalledWith('call', {
      req: {
        op: 'syncForward',
        params: {
          rootId: 'r1',
          mainRel: 'main.tex',
          texRel: 'ch/a.tex',
          line: 12,
        },
      },
    });
  });

  it('inverse returns a relative hit and maps refusals to ok:false', async () => {
    vi.mocked(invoke).mockResolvedValueOnce({
      op: 'syncInverse',
      result: { rel: 'ch/a.tex', line: 7 },
    });
    expect(await inverse_sync(main, 2, 10, 20)).toEqual({
      ok: true,
      rel: 'ch/a.tex',
      line: 7,
      error: null,
    });
    vi.mocked(invoke).mockRejectedValueOnce('no compiled output for main.tex');
    expect(await inverse_sync(main, 1)).toMatchObject({
      ok: false,
      error: 'no compiled output for main.tex',
    });
  });
});
