import { expect, it } from 'vitest';
import { errorText } from './errorText';

it('stringifies what was thrown and cuts it at 200, or at a length', () => {
  expect(errorText(new Error('boom'))).toBe('Error: boom');
  expect(errorText('x'.repeat(300))).toBe('x'.repeat(200));
  expect(errorText('x'.repeat(300), 120)).toBe('x'.repeat(120));
});
