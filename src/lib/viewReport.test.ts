import { expect, it, vi } from 'vitest';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async () => ({ op: 'viewReport' })) }));

import { invoke } from '@tauri-apps/api/core';
import { reportPreview } from './viewReport';

it('tells once how the preview took each writing of a pdf', () => {
  const source = { rootId: 'r1', rootPath: '/p', mainRel: 'main.tex' };
  const broken = new Error('Invalid PDF structure');
  reportPreview(source, '1');
  reportPreview(source, '2', broken);
  reportPreview(source, '2', broken);
  reportPreview(source, '1');
  const told = vi.mocked(invoke).mock.calls.map(([, args]) => args);
  const report = (preview: object) => ({
    req: { op: 'viewReport', params: { rootId: 'r1', rel: null, preview } },
  });
  expect(told).toEqual([
    report({ type: 'ok', main: 'main.tex', stamp: '1' }),
    report({ type: 'failed', main: 'main.tex', error: 'Invalid PDF structure' }),
  ]);
});
