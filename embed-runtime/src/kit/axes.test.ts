import { describe, expect, it } from 'vitest';
import { axisTicks } from './axes';
import { band, linear } from './scales';

describe('kit axes', () => {
  it('places ticks of a continuous scale with formatted labels', () => {
    const t = axisTicks(linear({ domain: [0, 1], range: [0, 100] }), 2, (v) => `${v * 100}%`);
    expect(t).toEqual([
      { position: 0, text: '0%' },
      { position: 50, text: '50%' },
      { position: 100, text: '100%' },
    ]);
  });

  it('places one tick per band at its middle', () => {
    const t = axisTicks(band(['a', 'b'], [0, 100], 0));
    expect(t).toEqual([
      { position: 25, text: 'a' },
      { position: 75, text: 'b' },
    ]);
  });
});
