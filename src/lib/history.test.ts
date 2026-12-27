import { describe, it, expect, vi } from 'vitest';
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
import { invoke } from '@tauri-apps/api/core';
import { historyStore, setHistoryStore } from './history';
import { desktopHistory } from './history.tauri';

describe('history seam', () => {
  it('returns raw revision bytes, and the reason when the store refuses', async () => {
    setHistoryStore(desktopHistory);
    vi.mocked(invoke).mockResolvedValueOnce(new Uint8Array([0xff, 0x00]).buffer);
    expect(await historyStore().restoreRevision('p', 'a.tex', '1', null)).toEqual(
      new Uint8Array([0xff, 0]),
    );
    vi.mocked(invoke).mockRejectedValueOnce('it is over 2 MB');
    const unsaved = { text: 'typed', base: 'body' };
    await expect(historyStore().restoreRevision('p', 'a.tex', '9', unsaved)).rejects.toBe(
      'it is over 2 MB',
    );
    expect(invoke).toHaveBeenLastCalledWith('blob', {
      req: { op: 'historyRestore', params: { rootId: 'p', rel: 'a.tex', rev: '9', unsaved } },
    });
  });
});
