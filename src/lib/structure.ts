// structure.ts — the document-structure seam.
//
// One parser for every surface: the Rust `mfw-structure` crate, reached over
// IPC. Callers hand over text they already hold (the live buffer) and get
// records back; nothing here touches the fs.

import type { OutlineDoc } from './generated/api';

export interface StructureProvider {
  /** The outline of a root-relative file's `text`. */
  outline(rootId: string, rel: string, text: string): Promise<OutlineDoc>;
}

let impl: StructureProvider | null = null;

/** Register the platform implementation. Called once at boot. */
export function setStructure(next: StructureProvider) {
  impl = next;
}

export function structure(): StructureProvider {
  if (!impl) throw new Error('structure provider not configured');
  return impl;
}
