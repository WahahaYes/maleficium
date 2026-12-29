import { useEffect, useMemo, useState } from 'react';
import type { OutlineEntry } from '../lib/generated/structure';
import { partsOf, type ProjectFile } from '../lib/projectFile';
import { request } from '../lib/service.tauri';

// The active buffer's outline, debounced 500ms. Full-fidelity entries
// (parse cap 1000). `sections` feeds the article sync.
export function useOutline(tex: string, fileName: ProjectFile | null) {
  const [entries, setEntries] = useState<OutlineEntry[]>([]);
  useEffect(() => {
    // A reply for a superseded buffer is dropped: parses resolve async.
    let stale = false;
    const t = setTimeout(() => {
      if (!fileName) {
        setEntries([]);
        return;
      }
      request('outline', { ...partsOf(fileName), text: tex })
        .then(({ entries }) => {
          if (!stale) setEntries(entries);
        })
        .catch(() => {
          /* outline never blocks editing */
        });
    }, 500);
    return () => {
      stale = true;
      clearTimeout(t);
    };
  }, [tex, fileName]);
  const sections = useMemo(
    () =>
      entries.filter((o) => o.kind === 'section').map((o) => ({ line: o.line, title: o.title })),
    [entries],
  );
  return { entries, sections };
}
