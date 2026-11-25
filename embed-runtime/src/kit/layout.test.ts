import { describe, expect, it } from 'vitest';
import { heightFor, plotArea } from './layout';

describe('kit layout', () => {
  it('leaves the plotting rectangle inside the margins, never empty', () => {
    expect(plotArea(400, 300)).toMatchObject({ innerWidth: 332, innerHeight: 236, left: 52 });
    expect(plotArea(400, 300, { left: 10, right: 10 })).toMatchObject({ innerWidth: 380 });
    expect(plotArea(20, 20)).toMatchObject({ innerWidth: 1, innerHeight: 1 });
  });

  it('derives a height from the width within bounds', () => {
    const cases: [number, number][] = [
      [320, 200],
      [100, 160],
      [2000, 480],
    ];
    for (const [w, want] of cases) expect(heightFor(w)).toBe(want);
  });
});
