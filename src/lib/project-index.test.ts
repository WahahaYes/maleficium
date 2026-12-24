import { describe, it, expect } from 'vitest';
import { overlayDelta } from './project-index';

describe('overlay delta', () => {
  it('sends changed dirty text and lifts overlays of clean or closed buffers', () => {
    const sent = new Map([
      ['a.tex', 'old'],
      ['b.tex', 'same'],
      ['c.tex', 'gone'],
    ]);
    const dirty = new Map([
      ['a.tex', 'new'],
      ['b.tex', 'same'],
      ['d.tex', 'fresh'],
    ]);
    expect(overlayDelta(sent, dirty)).toEqual([
      ['a.tex', 'new'],
      ['d.tex', 'fresh'],
      ['c.tex', null],
    ]);
    expect(overlayDelta(new Map(), new Map())).toEqual([]);
  });
});
