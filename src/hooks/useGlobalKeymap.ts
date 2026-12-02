import { useEffect, type MutableRefObject } from 'react';
import type { BufferState } from '../lib/buffers';
import { chordCommand } from '../lib/keymap';
import { useLatest } from './useLatest';

export interface KeymapActions {
  menuAction: (id: string) => void;
  select: (path: string) => void;
}

// The window-level keymap. It subscribes once and calls the latest actions,
// so a chord never runs against stale render state. A chord runs its command
// through the command table, which declines while the command is disabled;
// the key is never left to the webview.
export function useGlobalKeymap(
  actions: KeymapActions,
  buffersRef: MutableRefObject<Map<string, BufferState>>,
  fileNameRef: MutableRefObject<string>,
) {
  const act = useLatest(actions);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const a = act.current;
      const id = chordCommand(e);
      if (id) {
        e.preventDefault();
        a.menuAction(id);
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key === 'Tab') {
        // Tab cycling when the tab strip is not focused; global fallback:
        const keys = [...buffersRef.current.keys()];
        if (keys.length > 1) {
          e.preventDefault();
          const i = keys.indexOf(fileNameRef.current);
          const n = e.shiftKey ? (i - 1 + keys.length) % keys.length : (i + 1) % keys.length;
          a.select(keys[n]);
        }
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [act, buffersRef, fileNameRef]);
}
