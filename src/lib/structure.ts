// structure.ts — the document-structure seam.
//
// One parser for every surface: the Rust `maleficium-structure` crate. The
// desktop impl reaches it over IPC; a web client compiles the same crate to
// wasm and runs it in the page (no server round trip). Callers hand over
// text they already hold (the live buffer) and get records back; nothing
// here touches the fs.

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
