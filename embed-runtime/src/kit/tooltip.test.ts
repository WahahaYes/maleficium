import { describe, expect, it } from 'vitest';
import { MAX_ROWS, MAX_VALUE, contentOf, place } from './tooltip';

describe('kit tooltip', () => {
  it('turns a record into a title and rows, as text only', () => {
    expect(
      contentOf({ title: 'T', a: 1, b: 'x', c: true, d: null, e: [1], f: Number.NaN }),
    ).toEqual({
      title: 'T',
      rows: [
        ['a', '1'],
        ['b', 'x'],
        ['c', 'true'],
      ],
    });
    expect(contentOf({})).toBeNull();
    expect(contentOf({ a: '<img src=x onerror=alert(1)>' })!.rows![0][1]).toBe(
      '<img src=x onerror=alert(1)>',
    );
  });

  it('bounds rows and text length', () => {
    const many = Object.fromEntries(Array.from({ length: 30 }, (_, i) => [`k${i}`, i]));
    expect(contentOf(many)!.rows).toHaveLength(MAX_ROWS);
    expect(contentOf({ a: 'x'.repeat(500) })!.rows![0][1]).toHaveLength(MAX_VALUE);
  });

  it('places beside the pointer, flips at the edges and stays inside', () => {
    expect(place(10, 10, 50, 20, 400, 300)).toEqual({ left: 22, top: 22 });
    expect(place(390, 290, 50, 20, 400, 300)).toEqual({ left: 328, top: 258 });
    const p = place(5, 5, 500, 400, 400, 300);
    expect(p.left).toBeGreaterThanOrEqual(4);
    expect(p.top).toBeGreaterThanOrEqual(4);
  });
});
