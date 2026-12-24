// useBufferSync.ts — keep the project index in line with unsaved buffers.
//
// Each dirty buffer inside the project is laid over its file in the index
// (debounced while typing); a buffer that is saved, reverted or closed lifts
// its overlay. A new project starts from none: opening the index drops this
// window's. The returned function does it at once and resolves when the index
// has them.

import { useCallback, useEffect, useRef } from 'react';
import { emitFailure } from '../lib/events';
import { overlayDelta, projectIndex } from '../lib/project-index';
import type { BufferState } from '../lib/buffers';
import { workspace } from '../lib/workspace';

const OVERLAY_DEBOUNCE_MS = 300;

export function useBufferSync(
  projectId: string | null,
  buffers: ReadonlyMap<string, BufferState>,
  relInProject: (abs: string) => string | null,
) {
  const sent = useRef(new Map<string, string>());
  useEffect(() => {
    sent.current = new Map();
  }, [projectId]);

  const pending = useRef<Promise<unknown>>(Promise.resolve());
  const sync = useCallback(async () => {
    if (!projectId) return;
    const dirty = new Map<string, string>();
    for (const [path, b] of workspace.get().buffers) {
      const rel = relInProject(path);
      if (rel && b.dirty) dirty.set(rel, b.value);
    }
    const delta = overlayDelta(sent.current, dirty);
    for (const [rel, text] of delta) {
      if (text === null) sent.current.delete(rel);
      else sent.current.set(rel, text);
    }
    const send = ([rel, text]: (typeof delta)[number]) =>
      projectIndex()
        .bufferSync(projectId, rel, text)
        .catch((e: unknown) =>
          emitFailure(
            'fs',
            'system',
            'project index not updated',
            e,
            { action: 'index.failed', root: projectId },
            'warn',
          ),
        );
    // One after the other, so an older text never lands last.
    pending.current = pending.current.then(() => Promise.all(delta.map(send)));
    await pending.current;
  }, [projectId, relInProject]);

  useEffect(() => {
    const t = setTimeout(() => void sync(), OVERLAY_DEBOUNCE_MS);
    return () => clearTimeout(t);
  }, [buffers, sync]);
  return sync;
}
