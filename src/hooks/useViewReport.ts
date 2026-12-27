// useViewReport.ts — tells the session what the window shows: its log lists it,
// and the main file goes by the .tex file opened last.

import { useCallback, useEffect, useRef } from 'react';
import type { PreviewShown } from '../lib/generated/api';
import { mainOf, partsOf, type ProjectFile } from '../lib/projectFile';
import { request } from '../lib/service.tauri';

const SETTLED_MS = 500;

/** One that does not arrive leaves the log and the main file as they were. */
const send = (
  rootId: string,
  shown: { rel: string | null; opened: boolean; preview: PreviewShown | null },
) =>
  request('viewReport', { rootId, ...shown }).then(
    () => {},
    () => {},
  );

/**
 * Tells which file shows, once it has settled, and whether the
 * user `opened` it or it shows because another one closed. The returned
 * function tells it at once and resolves when the session has it.
 */
export function useViewReport(file: ProjectFile | null, opened: boolean) {
  const due = useRef<(() => void) | null>(null);
  const sent = useRef(Promise.resolve());
  useEffect(() => {
    if (!file) return;
    const { rootId, rel } = partsOf(file);
    const tell = () => {
      stop();
      // One after the other, so an older one never lands last.
      sent.current = sent.current.then(() => send(rootId, { rel, opened, preview: null }));
    };
    const t = setTimeout(tell, SETTLED_MS);
    const stop = () => {
      clearTimeout(t);
      due.current = null;
    };
    due.current = tell;
    return stop;
  }, [file, opened]);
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
export function reportPreview(source: ProjectFile, stamp: string, error?: unknown) {
  const { rootId, mainRel } = mainOf(source);
  const failed = error !== undefined;
  const telling = JSON.stringify([source, stamp, failed]);
  if (telling === lastTold) return;
  lastTold = telling;
  const why = error instanceof Error ? error.message : String(error);
  const preview: PreviewShown = failed
    ? { type: 'failed', main: mainRel, error: why }
    : { type: 'ok', main: mainRel, stamp };
  void send(rootId, { rel: null, opened: false, preview });
}
