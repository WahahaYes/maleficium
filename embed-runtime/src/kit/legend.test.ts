import { describe, expect, it } from 'vitest';
import { toggleKey } from './legend';

describe('kit legend', () => {
  it('toggles a key in and out of the hidden set', () => {
    expect(toggleKey([], 'a')).toEqual(['a']);
    expect(toggleKey(['a', 'b'], 'a')).toEqual(['b']);
  });
});
