import { expect, it, vi } from 'vitest';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async () => ({ op: 'viewReport' })) }));

import { invoke } from '@tauri-apps/api/core';
import { fileIn } from '../lib/projectFile';
import { reportPreview } from './useViewReport';

it('tells how the preview took a pdf once, however often it opens it', () => {
  const source = fileIn('r1', 'main.tex');
  const broken = new Error('Invalid PDF structure');
  reportPreview(source, '1');
  reportPreview(source, '1');
  reportPreview(source, '2', broken);
  reportPreview(source, '2', broken);
  reportPreview(source, '1');
  const told = vi.mocked(invoke).mock.calls.map(([, args]) => args);
  const report = (preview: object) => ({
    req: { op: 'viewReport', params: { rootId: 'r1', rel: null, opened: false, preview } },
  });
  const opened = report({ type: 'ok', main: 'main.tex', stamp: '1' });
  expect(told).toEqual([
    opened,
    report({ type: 'failed', main: 'main.tex', error: 'Invalid PDF structure' }),
    opened,
  ]);
});
