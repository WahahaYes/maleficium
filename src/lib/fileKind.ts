// fileKind.ts — what a file opens as, by its extension.

import { TEXT_EXTENSIONS } from './generated/structure';

const TEXT = new Set(['', ...TEXT_EXTENSIONS]);
const IMAGES = new Set(['.png', '.jpg', '.jpeg', '.gif', '.bmp', '.webp', '.svg']);

/** The extension of a project file, in lower case and with its dot; '' without one. */
export function extOf(path: string): string {
  return /\.[^./]*$/.exec(path)?.[0].toLowerCase() ?? '';
}

/** Text opens in the editor, and everything else in a preview. */
export function kindOf(path: string): 'text' | 'image' | 'pdf' | 'binary' {
  const ext = extOf(path);
  if (TEXT.has(ext)) return 'text';
  return IMAGES.has(ext) ? 'image' : ext === '.pdf' ? 'pdf' : 'binary';
}
