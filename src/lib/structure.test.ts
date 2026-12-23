import { describe, it, expect, vi } from 'vitest';
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
import { invoke } from '@tauri-apps/api/core';
import { setStructure, structure } from './structure';
import { desktopStructure } from './structure.tauri';

describe('structure seam', () => {
  it('desktop impl outlines the text the editor holds', async () => {
    setStructure(desktopStructure);
    vi.mocked(invoke).mockResolvedValueOnce({
      op: 'outline',
      result: { entries: [], truncated: 0 },
    });
    await structure().outline('p', 'a.tex', '\\section{A}');
    expect(invoke).toHaveBeenLastCalledWith('core_request', {
      req: { op: 'outline', params: { rootId: 'p', rel: 'a.tex', text: '\\section{A}' } },
    });
  });
});
