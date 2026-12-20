// compile.tauri.ts — desktop-only compile commands outside the core
// contract.

import { invoke } from '@tauri-apps/api/core';
import type { BundleExported } from './generated/api';

/** Export the project's single-file bundle to its scratch folder and open it. */
export function openPreview(rootId: string, mainRel: string): Promise<BundleExported> {
  return invoke<BundleExported>('preview_in_browser', { rootId, mainRel });
}
