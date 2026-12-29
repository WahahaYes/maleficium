// useViewReport.ts — tells the session which file the user opened: the main
// file goes by the .tex file opened last.

import { useCallback, useEffect, useRef } from 'react';
import { partsOf, type ProjectFile } from '../lib/projectFile';
import { request } from '../lib/service.tauri';

const SETTLED_MS = 500;

/**
 * Tells that the user opened `file`, once it has settled. The returned
 * function tells it at once and resolves when the session has it.
 */
export function useViewReport(file: ProjectFile | null) {
  const due = useRef<(() => void) | null>(null);
  const sent = useRef(Promise.resolve());
  useEffect(() => {
    if (!file) return;
    const tell = () => {
      stop();
      // One after the other, so an older one never lands last. One that does
      // not arrive leaves the main file as it was.
      sent.current = sent.current.then(() =>
        request('viewReport', partsOf(file)).then(
          () => {},
          () => {},
        ),
      );
    };
    const t = setTimeout(tell, SETTLED_MS);
    const stop = () => {
      clearTimeout(t);
      due.current = null;
    };
    due.current = tell;
    return stop;
  }, [file]);
  return useCallback(async () => {
    due.current?.();
    await sent.current;
  }, []);
}
