// useViewReport.ts — tells the session's log what the window shows.

import { useEffect } from 'react';
import type { PreviewShown } from '../lib/generated/api';
import type { PreviewSource } from '../lib/preview-bus';
import { request } from '../lib/service.tauri';

const SETTLED_MS = 500;

/** Only the log misses a report that did not arrive. */
const send = (rootId: string, rel: string | null, preview: PreviewShown | null) =>
  void request('viewReport', { rootId, rel, preview }).catch(() => {});

/** Tells which file of the project shows, once it has settled. */
export function useViewReport(projectId: string | null, rel: string | null) {
  useEffect(() => {
    if (!projectId || !rel) return;
    const t = setTimeout(() => send(projectId, rel, null), SETTLED_MS);
    return () => clearTimeout(t);
  }, [projectId, rel]);
}

let lastTold = '';

/**
 * Tells that the preview opened the pdf of `source` that `stamp` names, or
 * could not for `error`: once, however often the preview opens it again.
 */
export function reportPreview({ rootId, mainRel }: PreviewSource, stamp: string, error?: unknown) {
  const failed = error !== undefined;
  const telling = JSON.stringify([rootId, mainRel, stamp, failed]);
  if (telling === lastTold) return;
  lastTold = telling;
  const why = error instanceof Error ? error.message : String(error);
  send(
    rootId,
    null,
    failed ? { type: 'failed', main: mainRel, error: why } : { type: 'ok', main: mainRel, stamp },
  );
}
