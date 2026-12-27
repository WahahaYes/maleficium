import { describe, it, expect } from 'vitest';
import { matchNames, treeOf } from './files';
import {
  updateBuffer,
  markSaved,
  changesDisk,
  enforceBufferCap,
  renameBuffer,
  dropBuffer,
  reloadBuffer,
  type BufferState,
} from './buffers';
import { fileIn, type ProjectFile } from './projectFile';

/** The file `rel` of the project p1. */
const p = (rel: string) => fileIn('p1', rel);

describe('the filtered tree', () => {
  it('a filter finds a name in any folder and keeps the folders around it, which come first', () => {
    const files = [
      'a/deep/Intro.tex',
      'b/intro.tex',
      'intro/other.tex',
      'main.tex',
      're\u0301sume\u0301.tex',
    ];
    expect(treeOf(p(''), matchNames(files, ' intro'))).toEqual([
      {
        name: 'a',
        path: p('a'),
        type: 'dir',
        children: [
          {
            name: 'deep',
            path: p('a/deep'),
            type: 'dir',
            children: [{ name: 'Intro.tex', path: p('a/deep/Intro.tex'), type: 'file' }],
          },
        ],
      },
      {
        name: 'b',
        path: p('b'),
        type: 'dir',
        children: [{ name: 'intro.tex', path: p('b/intro.tex'), type: 'file' }],
      },
    ]);
    expect(matchNames(files, 'r\u00e9s')).toEqual(['re\u0301sume\u0301.tex']);
    const names = treeOf(p(''), ['b.tex', 'A.tex', 'z/c.tex', 'Y/d.tex']).map((e) => e.name);
    expect(names).toEqual(['Y', 'z', 'A.tex', 'b.tex']);
  });
});

describe('buffers dirty tracking', () => {
  it('an echo of the loaded value is not an edit', () => {
    // The editor re-emits its text when the doc is set externally (file
    // switch, reload). That echo must not dirty the buffer, or autosave
    // rewrites a file the user never touched.
    const m = new Map([
      [p('a.tex'), { value: 'loaded', dirty: false, disk: 'loaded', version: 0 }],
    ]);
    const echoed = updateBuffer(m, p('a.tex'), 'loaded');
    expect(echoed.get(p('a.tex'))?.dirty).toBe(false);
    expect(echoed.get(p('a.tex'))?.version).toBe(0);
    expect(echoed).toBe(m);
    // A real change still dirties.
    const edited = updateBuffer(m, p('a.tex'), 'loaded!');
    expect(edited.get(p('a.tex'))?.dirty).toBe(true);
    expect(edited.get(p('a.tex'))?.version).toBe(1);
    expect(edited).not.toBe(m);
  });
  it('dirty survives unrelated updates until saved', () => {
    const edited = updateBuffer(reloadBuffer(new Map(), p('a.tex'), 'a'), p('a.tex'), 'a2');
    edited.set(p('b.tex'), { value: 'b', dirty: false, disk: 'b', version: 0 });
    expect(edited.get(p('a.tex'))?.dirty).toBe(true);
    const saved = markSaved(edited, p('a.tex'), 'a2');
    expect(saved.get(p('a.tex'))?.dirty).toBe(false);
  });
  it('a save changes disk only when the text differs from it', () => {
    const buf = { value: 'a', dirty: true, disk: 'a', version: 2 };
    // Typed then undone: dirty, yet the save rewrites the same bytes.
    expect(changesDisk(buf, 'a')).toBe(false);
    expect(changesDisk(buf, 'a2')).toBe(true);
    expect(changesDisk(undefined, 'a')).toBe(true);
  });
});

describe('buffer cap', () => {
  it('eviction drops oldest clean first, never dirty', () => {
    const m = new Map<ProjectFile, BufferState>();
    for (let i = 0; i < 11; i++) {
      m.set(p(`f${i}.tex`), { dirty: i === 10, value: `v${i}`, disk: `v${i}`, version: 0 });
    }
    const kept = enforceBufferCap(m, p('f10.tex'));
    expect(kept.size).toBe(10);
    expect(kept.get(p('f10.tex'))?.dirty).toBe(true);
    expect(kept.has(p('f0.tex'))).toBe(false);
  });
});

describe('buffer file-op transforms', () => {
  const b = { value: 'x', dirty: true, disk: '', version: 2 };

  it('renameBuffer re-keys and keeps the state object', () => {
    const next = renameBuffer(new Map([[p('a'), b]]), p('a'), p('b'));
    expect(next.get(p('b'))).toBe(b);
    expect(next.has(p('a'))).toBe(false);
  });

  it('renameBuffer and dropBuffer return the same map when nothing matches', () => {
    const m = new Map([[p('a'), b]]);
    expect(renameBuffer(m, p('z'), p('y'))).toBe(m);
    expect(dropBuffer(m, p('z'))).toBe(m);
    expect(dropBuffer(m, p('a')).has(p('a'))).toBe(false);
  });

  it('reloadBuffer replaces with clean content and bumps the version', () => {
    const next = reloadBuffer(new Map([[p('a'), b]]), p('a'), 'disk');
    expect(next.get(p('a'))).toEqual({ value: 'disk', dirty: false, disk: 'disk', version: 3 });
    expect(reloadBuffer(new Map(), p('n'), 'd').get(p('n'))?.version).toBe(1);
  });
});
