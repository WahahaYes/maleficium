// preview-bus.ts — which pdf the preview shows, and the app's requests to it
// (zoom).

import { mainOf, type ProjectFile } from './projectFile';
import type { SessionProject } from './session';
import type { ZoomAction } from './zoom';

/** The pdf on show. */
export interface PreviewDoc {
  /** The main file it was compiled from. */
  source: ProjectFile;
  /** Which writing of the pdf it is: a new one opens again. */
  stamp: string;
}

/** The pdf of `source`, by what the session said of its project's `outputs`. */
export function previewOf(
  outputs: SessionProject['outputs'] | undefined,
  source: ProjectFile | null,
): PreviewDoc | null {
  const output = source && outputs?.get(mainOf(source).mainRel);
  if (!output) return null;
  return { source, stamp: `${output.mtimeMs}-${output.bytes}` };
}

type ZoomCb = (a: ZoomAction) => void;
const zoomListeners = new Set<ZoomCb>();

/** Ask the shown preview to zoom (menus, chords); nothing happens when none is shown. */
export function requestZoom(a: ZoomAction) {
  zoomListeners.forEach((cb) => cb(a));
}

export function onZoomRequest(cb: ZoomCb) {
  zoomListeners.add(cb);
  return () => {
    zoomListeners.delete(cb);
  };
}
