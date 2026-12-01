import { describe, expect, it } from 'vitest';
import { snap } from './controls';

describe('kit controls', () => {
  it('holds a slider value in range and on its step', () => {
    const cases: [number, number, number, number | undefined, number][] = [
      [5, 0, 10, 1, 5],
      [5.4, 0, 10, 1, 5],
      [-3, 0, 10, 1, 0],
      [99, 0, 10, 3, 9],
      [0.30000000000000004, 0, 1, 0.1, 0.3],
      [7, 2, 10, 5, 7],
      [4.2, 0, 10, undefined, 4.2],
      [Number.NaN, 1, 10, 1, 1],
    ];
    for (const [v, min, max, step, want] of cases) expect(snap(v, min, max, step)).toBe(want);
  });
});
