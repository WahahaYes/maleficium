import { describe, expect, it } from 'vitest';
import {
  band,
  categorical,
  diverging,
  formatNumber,
  linear,
  log,
  niceDomain,
  niceTicks,
  sequential,
} from './scales';

describe('kit scales', () => {
  it('maps a linear domain to a range and back, clamping on request', () => {
    const s = linear({ domain: [0, 10], range: [100, 0] });
    expect(s(0)).toBe(100);
    expect(s(2.5)).toBe(75);
    expect(s.invert(75)).toBe(2.5);
    expect(s(20)).toBe(-100);
    expect(linear({ domain: [0, 10], range: [100, 0], clamp: true })(20)).toBe(0);
    expect(linear({ domain: [3, 3], range: [0, 10] })(3)).toBe(5);
  });

  it('picks round ticks and nice domains', () => {
    const cases: [number, number, number, number[]][] = [
      [0, 10, 5, [0, 2, 4, 6, 8, 10]],
      [0, 1, 5, [0, 0.2, 0.4, 0.6, 0.8, 1]],
      [3, 3, 5, [3]],
      [10, 0, 2, [0, 5, 10]],
    ];
    for (const [lo, hi, n, want] of cases) expect(niceTicks(lo, hi, n)).toEqual(want);
    expect(niceDomain(0.13, 9.2)).toEqual([0, 10]);
    expect(niceDomain(2, 2)).toEqual([1, 3]);
  });

  it('maps a log domain by decades and refuses zero', () => {
    const s = log({ domain: [1, 1000], range: [0, 300] });
    expect(s(10)).toBeCloseTo(100);
    expect(s.invert(200)).toBeCloseTo(100);
    expect(s.ticks(10)).toEqual([1, 2, 5, 10, 20, 50, 100, 200, 500, 1000]);
    expect(() => log({ domain: [0, 10], range: [0, 1] })).toThrow();
  });

  it('lays bands evenly with padding, in either direction', () => {
    const b = band(['a', 'b'], [0, 100], 0.2);
    expect(b.bandwidth).toBe(40);
    expect(b('a')).toBe(5);
    expect(b.center('b')).toBe(75);
    expect(Number.isNaN(b('zzz'))).toBe(true);
    const down = band(['a', 'b'], [100, 0], 0);
    expect(down.center('a')).toBe(75);
  });

  it('colours from the theme tokens only', () => {
    const cat = categorical(['x', 'y']);
    expect(cat('x')).toBe('var(--m-cat-1)');
    expect(cat('y')).toBe('var(--m-cat-2)');
    expect(categorical(Array.from({ length: 9 }, (_, i) => String(i)))('8')).toBe('var(--m-cat-1)');
    const seq = sequential([0, 4]);
    expect(seq(0)).toBe('var(--m-seq-1)');
    expect(seq(4)).toBe('color-mix(in srgb, var(--m-seq-5) 100%, var(--m-seq-4))');
    expect(seq(0.5)).toBe('color-mix(in srgb, var(--m-seq-2) 50%, var(--m-seq-1))');
    const div = diverging([-2, 2]);
    expect(div(0)).toBe('color-mix(in srgb, var(--m-div-high) 0%, var(--m-div-mid))');
    expect(div(-1)).toBe('color-mix(in srgb, var(--m-div-low) 50%, var(--m-div-mid))');
    expect(div(2)).toContain('--m-div-high) 100%');
  });

  it('writes short tick labels', () => {
    const cases: [number, string][] = [
      [0, '0'],
      [0.1 + 0.2, '0.3'],
      [1234, '1234'],
      [2500000, '2.5e6'],
      [0.0001, '1.0e-4'],
    ];
    for (const [v, want] of cases) expect(formatNumber(v)).toBe(want);
  });
});
