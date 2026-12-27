import { describe, it, expect } from 'vitest';
import { matchNames, treeOf } from './files';
import { changesDisk } from './buffers';
import { fileIn } from './projectFile';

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
  it('a save changes disk only when the text differs from it', () => {
    const buf = { value: 'a', dirty: true, disk: 'a', version: 2 };
    // Typed then undone: dirty, yet the save rewrites the same bytes.
    expect(changesDisk(buf, 'a')).toBe(false);
    expect(changesDisk(buf, 'a2')).toBe(true);
    expect(changesDisk(undefined, 'a')).toBe(true);
  });
});
