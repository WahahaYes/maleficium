import { useEffect } from 'react';
import { chordCommand, containHeldKey, inModal } from '../lib/keymap';
import type { ProjectFile } from '../lib/projectFile';
import { workspace } from '../lib/workspace';
import { useLatest } from './useLatest';

export interface KeymapActions {
  menuAction: (id: string) => void;
  select: (path: ProjectFile) => void;
}

// The window-level keymap. It subscribes once and calls the latest actions,
// so a chord never runs against stale render state. A chord runs its command
// through the command table, which declines while the command is disabled;
// the key is never left to the webview. No chord runs from inside a modal
// dialog; the dialog's own keys (Escape, Enter) still reach it.
export function useGlobalKeymap(actions: KeymapActions) {
  const act = useLatest(actions);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (inModal(e.target)) return;
      const a = act.current;
      const id = chordCommand(e);
      if (id) {
        e.preventDefault();
        a.menuAction(id);
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key === 'Tab') {
        // Tab cycling when the tab strip is not focused; global fallback:
        const { buffers, active } = workspace.get();
        const keys = [...buffers.keys()];
        if (keys.length > 1) {
          e.preventDefault();
          const i = active ? keys.indexOf(active.path) : -1;
          const n = e.shiftKey ? (i - 1 + keys.length) % keys.length : (i + 1) % keys.length;
          a.select(keys[n]);
        }
      }
    };
    const contain = containHeldKey();
    window.addEventListener('keydown', contain, true);
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('keydown', contain, true);
      window.removeEventListener('keydown', onKey);
    };
  }, [act]);
}
