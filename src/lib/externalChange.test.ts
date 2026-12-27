import { describe, expect, it, vi, beforeEach } from 'vitest';
import { acknowledgeDisk, markSaved, reloadBuffer, updateBuffer } from './buffers';
import {
  decideExternal,
  holdWrites,
  onSaveRefused,
  restamped,
  touched,
  writesHeld,
} from './externalChange';
import { saveTex } from './files';
import { fileIn, type ProjectFile } from './projectFile';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

import { invoke } from '@tauri-apps/api/core';

/** The file `rel` of the project p1. */
const p = (rel: string) => fileIn('p1', rel);

const loaded = (text: string) => reloadBuffer(new Map(), p('a.tex'), text);

beforeEach(() => {
  vi.resetAllMocks();
  vi.mocked(invoke).mockResolvedValue({
    op: 'fileSave',
    result: null,
  });
});

describe('decideExternal', () => {
  it('ignores a disk that still holds the synced text', () => {
    const b = updateBuffer(loaded('a'), p('a.tex'), 'a edited').get(p('a.tex'))!;
    expect(decideExternal(b, 'a')).toBe('none');
  });
  it('reloads a clean buffer, in-place or rename-over alike (content decides)', () => {
    expect(decideExternal(loaded('a').get(p('a.tex'))!, 'b')).toBe('reload');
  });
  it('raises a conflict for unsaved edits against a different disk', () => {
    const b = updateBuffer(loaded('a'), p('a.tex'), 'mine').get(p('a.tex'))!;
    expect(decideExternal(b, 'theirs')).toBe('conflict');
  });
  it('syncs when the disk now matches the edits', () => {
    const b = updateBuffer(loaded('a'), p('a.tex'), 'same').get(p('a.tex'))!;
    expect(decideExternal(b, 'same')).toBe('sync');
  });
});

it('names the files whose stat changed since the last look', async () => {
  const stat = (mtimeMs: number) => ({
    op: 'fileStat',
    result: { size: 1, mtimeMs, isDir: false },
  });
  const stamps = new Map<ProjectFile, string>();
  const look = () => restamped([p('a.tex')], stamps);
  vi.mocked(invoke).mockResolvedValue(stat(1));
  expect(await look()).toEqual([p('a.tex')]);
  expect(await look()).toEqual([]);
  vi.mocked(invoke).mockResolvedValue(stat(2));
  expect(await look()).toEqual([p('a.tex')]);
  vi.mocked(invoke).mockResolvedValue({ op: 'fileStat', result: null });
  expect(await look()).toEqual([p('a.tex')]);
  expect(await look()).toEqual([]);
});

it.each([
  [['ch', 'ch.old'], ['ch/a.tex', 'chapter.tex'], ['ch/a.tex']],
  [['a.tex'], ['a.tex', 'a.tex.bak'], ['a.tex']],
  [['Ch'], ['ch/a.tex', 'ch2/a.tex'], ['ch/a.tex']],
])('a change of %s touches the open files it names or holds', (changed, open, want) => {
  // The same names in another project are other files.
  const others = open.map((rel) => fileIn('q1', rel));
  expect(touched([...open.map(p), ...others], changed.map(p))).toEqual(want.map(p));
});

describe('disk tracking', () => {
  it('a save records the written text as the disk', () => {
    const m = markSaved(updateBuffer(loaded('a'), p('a.tex'), 'b'), p('a.tex'), 'b');
    expect(m.get(p('a.tex'))).toMatchObject({ value: 'b', dirty: false, disk: 'b' });
  });
  it('keeping edits acknowledges the disk and leaves them dirty', () => {
    const m = acknowledgeDisk(updateBuffer(loaded('a'), p('a.tex'), 'mine'), p('a.tex'), 'theirs');
    const b = m.get(p('a.tex'))!;
    expect(b).toMatchObject({ value: 'mine', dirty: true, disk: 'theirs' });
    expect(decideExternal(b, 'theirs')).toBe('none');
  });
});

describe('saving through the service', () => {
  it('refuses to save over an unresolved disk change without calling the service', async () => {
    holdWrites(p('a.tex'), true);
    expect(writesHeld(p('a.tex'))).toBe(true);
    await expect(saveTex(p('a.tex'), 'mine')).rejects.toThrow(/changed on disk/);
    expect(invoke).not.toHaveBeenCalled();
    holdWrites(p('a.tex'), false);
    await saveTex(p('a.tex'), 'mine');
    expect(invoke).toHaveBeenLastCalledWith('call', {
      req: {
        op: 'fileSave',
        params: { rootId: 'p1', rel: 'a.tex', text: 'mine', base: null },
      },
    });
  });

  it('carries the synced base for the conflict check', async () => {
    await saveTex(p('b.tex'), 'mine', 'synced');
    expect(invoke).toHaveBeenLastCalledWith('call', {
      req: {
        op: 'fileSave',
        params: { rootId: 'p1', rel: 'b.tex', text: 'mine', base: 'synced' },
      },
    });
  });

  it('surfaces a conflict refusal, and has the file looked at', async () => {
    const look = vi.fn();
    const end = onSaveRefused(look);
    vi.mocked(invoke).mockRejectedValueOnce('changed on disk: reload or keep your edits first');
    await expect(saveTex(p('c.tex'), 'mine', 'synced')).rejects.toThrow(/changed on disk/);
    expect(look).toHaveBeenCalledExactlyOnceWith(p('c.tex'));
    end();
  });
});
