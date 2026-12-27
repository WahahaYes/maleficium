// project-index.ts — what the service's index of the open project is told: the
// unsaved buffers laid over its files, and where the caret is.

import type { DefinitionAtParams } from './generated/api';

/** A place in the editor: a 1-based line and a UTF-16 column of `text`, the buffer's text. */
export type EditorPlace = Pick<DefinitionAtParams, 'line' | 'col'> & { text: string };

/**
 * The overlay changes that bring the index in line with the buffers: text
 * for each dirty buffer whose value differs from what was sent, null for
 * each sent overlay whose buffer is clean or gone. Pure.
 */
export function overlayDelta(
  sent: ReadonlyMap<string, string>,
  dirty: ReadonlyMap<string, string>,
): Array<[string, string | null]> {
  const out: Array<[string, string | null]> = [];
  for (const [rel, text] of dirty) if (sent.get(rel) !== text) out.push([rel, text]);
  for (const rel of sent.keys()) if (!dirty.has(rel)) out.push([rel, null]);
  return out;
}
