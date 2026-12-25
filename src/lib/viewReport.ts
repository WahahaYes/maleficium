// viewReport.ts — tells the session's log what the window shows.

import type { PreviewShown } from './generated/api';
import type { PreviewSource } from './preview-bus';
import { request } from './service.tauri';

/** Only the log misses a report that did not arrive. */
const send = (rootId: string, rel: string | null, preview: PreviewShown | null) =>
  void request('viewReport', { rootId, rel, preview }).catch(() => {});

/** The window shows the file `rel`. */
export const reportFile = (rootId: string, rel: string) => send(rootId, rel, null);

const reported = new Set<string>();

/**
 * The preview opened the pdf of `source` that `stamp` names, or could not for
 * `error`. Each is told once, however often the preview opens it.
 */
export function reportPreview({ rootId, mainRel }: PreviewSource, stamp: string, error?: unknown) {
  const failed = error !== undefined;
  const key = JSON.stringify([rootId, mainRel, stamp, failed]);
  if (reported.has(key)) return;
  reported.add(key);
  const why = error instanceof Error ? error.message : String(error);
  send(
    rootId,
    null,
    failed ? { type: 'failed', main: mainRel, error: why } : { type: 'ok', main: mainRel, stamp },
  );
}
