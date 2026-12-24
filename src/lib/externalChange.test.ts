import { describe, expect, it, vi, beforeEach } from 'vitest';
import { acknowledgeDisk, getOrCreateBuffer, markSaved, updateBuffer } from './buffers';
import {
  decideExternal,
  holdWrites,
  onSaveRefused,
  restamped,
  touched,
  writesHeld,
} from './externalChange';
import { saveTex } from './files';
import { bindProjectRoot, clearProjectRoots } from './fs-provider';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

import { invoke } from '@tauri-apps/api/core';

function loaded(text: string) {
  const m = new Map();
  getOrCreateBuffer(m, '/p/a.tex', text);
  return m;
}

beforeEach(() => {
  vi.resetAllMocks();
  clearProjectRoots();
  bindProjectRoot('proj1', '/p');
  vi.mocked(invoke).mockResolvedValue({
    op: 'fileSave',
    result: { stored: true, rev: 'r1', deduped: false, reason: null },
  });
});

describe('decideExternal', () => {
  it('ignores a disk that still holds the synced text', () => {
    const b = updateBuffer(loaded('a'), '/p/a.tex', 'a edited').get('/p/a.tex')!;
    expect(decideExternal(b, 'a')).toBe('none');
  });
  it('reloads a clean buffer, in-place or rename-over alike (content decides)', () => {
    expect(decideExternal(loaded('a').get('/p/a.tex')!, 'b')).toBe('reload');
  });
  it('raises a conflict for unsaved edits against a different disk', () => {
    const b = updateBuffer(loaded('a'), '/p/a.tex', 'mine').get('/p/a.tex')!;
    expect(decideExternal(b, 'theirs')).toBe('conflict');
  });
  it('syncs when the disk now matches the edits', () => {
    const b = updateBuffer(loaded('a'), '/p/a.tex', 'same').get('/p/a.tex')!;
    expect(decideExternal(b, 'same')).toBe('sync');
  });
});

it('names the files whose stat changed since the last look', async () => {
  const stat = (mtimeMs: number) => ({
    op: 'fileStat',
    result: { size: 1, mtimeMs, isFile: true, isDir: false },
  });
  const stamps = new Map<string, string>();
  const look = () => restamped(['/p/a.tex', '/elsewhere/b.tex'], stamps);
  vi.mocked(invoke).mockResolvedValue(stat(1));
  expect(await look()).toEqual(['/p/a.tex']);
  expect(await look()).toEqual([]);
  vi.mocked(invoke).mockResolvedValue(stat(2));
  expect(await look()).toEqual(['/p/a.tex']);
  vi.mocked(invoke).mockResolvedValue({ op: 'fileStat', result: null });
  expect(await look()).toEqual(['/p/a.tex']);
  expect(await look()).toEqual([]);
});

it.each([
  [['/p/ch', '/p/ch.old'], ['/p/ch/a.tex', '/p/chapter.tex'], ['/p/ch/a.tex']],
  [['/p/a.tex'], ['/p/a.tex', '/p/a.tex.bak'], ['/p/a.tex']],
  [['C:\\p\\ch'], ['C:\\p\\Ch\\a.tex', 'C:\\p\\ch2\\a.tex'], ['C:\\p\\Ch\\a.tex']],
])('a change of %s touches the open files it names or holds', (changed, open, want) => {
  expect(touched(open, changed)).toEqual(want);
});

describe('disk tracking', () => {
  it('a save records the written text as the disk', () => {
    const m = markSaved(updateBuffer(loaded('a'), '/p/a.tex', 'b'), '/p/a.tex');
    expect(m.get('/p/a.tex')).toMatchObject({ value: 'b', dirty: false, disk: 'b' });
  });
  it('keeping edits acknowledges the disk and leaves them dirty', () => {
    const m = acknowledgeDisk(updateBuffer(loaded('a'), '/p/a.tex', 'mine'), '/p/a.tex', 'theirs');
    const b = m.get('/p/a.tex')!;
    expect(b).toMatchObject({ value: 'mine', dirty: true, disk: 'theirs' });
    expect(decideExternal(b, 'theirs')).toBe('none');
  });
});

describe('saving through the service', () => {
  it('refuses to save over an unresolved disk change without calling the service', async () => {
    holdWrites('/p/a.tex', true);
    expect(writesHeld('/p/a.tex')).toBe(true);
    await expect(saveTex('/p/a.tex', 'mine')).rejects.toThrow(/changed on disk/);
    expect(invoke).not.toHaveBeenCalled();
    holdWrites('/p/a.tex', false);
    await saveTex('/p/a.tex', 'mine');
    expect(invoke).toHaveBeenLastCalledWith('call', {
      req: {
        op: 'fileSave',
        params: { rootId: 'proj1', rel: 'a.tex', text: 'mine', base: null },
      },
    });
  });

  it('carries the synced base for the conflict check and returns the outcome', async () => {
    const outcome = await saveTex('/p/b.tex', 'mine', 'synced');
    expect(invoke).toHaveBeenLastCalledWith('call', {
      req: {
        op: 'fileSave',
        params: { rootId: 'proj1', rel: 'b.tex', text: 'mine', base: 'synced' },
      },
    });
    expect(outcome).toMatchObject({ stored: true, rev: 'r1' });
  });

  it('surfaces a conflict refusal, and has the file looked at', async () => {
    const look = vi.fn();
    const end = onSaveRefused(look);
    vi.mocked(invoke).mockRejectedValueOnce('changed on disk: reload or keep your edits first');
    await expect(saveTex('/p/c.tex', 'mine', 'synced')).rejects.toThrow(/changed on disk/);
    expect(look).toHaveBeenCalledExactlyOnceWith('/p/c.tex');
    end();
  });

  it('refuses a path outside every open project', async () => {
    await expect(saveTex('/q/a.tex', 'mine')).rejects.toThrow(/outside any open project/);
    expect(invoke).not.toHaveBeenCalled();
  });
});
