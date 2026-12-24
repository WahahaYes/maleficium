// structure.tauri.ts — desktop implementation of the structure seam: the
// Rust crate over the operation contract.

import { request } from './service.tauri';
import type { StructureProvider } from './structure';

export const desktopStructure: StructureProvider = {
  outline: (rootId, rel, text) => request('outline', { rootId, rel, text }),
};
