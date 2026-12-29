// useViewReport.ts — tells the session which file the user opened: the main
// file goes by the .tex file opened last.

import { useCallback, useEffect, useRef } from 'react';
import { partsOf, type ProjectFile } from '../lib/projectFile';
import { request } from '../lib/service.tauri';

/**
 * Tells that the user opened `file`. The returned function resolves when the
 * session has it.
 */
export function useViewReport(file: ProjectFile | null) {
  const sent = useRef<Promise<unknown>>(Promise.resolve());
  useEffect(() => {
    if (!file) return;
    // One after the other, so an older one never lands last. One that does
    // not arrive leaves the main file as it was.
    sent.current = sent.current.then(() => request('viewReport', partsOf(file))).catch(() => {});
  }, [file]);
  return useCallback(() => sent.current, []);
}
