// useViewReport.ts — tells the session what the window shows: its log lists it,
// and the main file goes by the .tex file opened last.

import { useCallback, useEffect, useRef } from 'react';
import type { PreviewShown } from '../lib/generated/api';
import type { PreviewSource } from '../lib/preview-bus';
import { request } from '../lib/service.tauri';

const SETTLED_MS = 500;

/** One that does not arrive leaves the log and the main file as they were. */
const send = (rootId: string, rel: string | null, preview: PreviewShown | null) =>
  request('viewReport', { rootId, rel, preview }).then(
    () => {},
    () => {},
  );

/**
 * Tells which file of the project shows, once it has settled. The returned
 * function tells it at once and resolves when the session has it.
 */
export function useViewReport(projectId: string | null, rel: string | null) {
  const due = useRef<(() => void) | null>(null);
  const sent = useRef(Promise.resolve());
  useEffect(() => {
    if (!projectId || !rel) return;
    const tell = () => {
      stop();
      // One after the other, so an older one never lands last.
      sent.current = sent.current.then(() => send(projectId, rel, null));
    };
    const t = setTimeout(tell, SETTLED_MS);
    const stop = () => {
      clearTimeout(t);
      due.current = null;
    };
    due.current = tell;
    return stop;
  }, [projectId, rel]);
  return useCallback(async () => {
    due.current?.();
    await sent.current;
  }, []);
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
  void send(
    rootId,
    null,
    failed ? { type: 'failed', main: mainRel, error: why } : { type: 'ok', main: mainRel, stamp },
  );
}
