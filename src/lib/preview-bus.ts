// preview-bus.ts — which pdf the preview shows, and the app's requests to it
// (zoom).

import { relUnder } from './paths';
import type { SessionProject } from './session';
import type { ZoomAction } from './zoom';

/** The main file whose output is shown, inside a granted session root. */
export interface PreviewSource {
  rootId: string;
  /** Desktop only: the root's absolute path, for mapping relative hits. */
  rootPath: string;
  mainRel: string;
}

/** A granted session root: the id commands take, and its desktop path. */
export type SessionRoot = { rootId: string; path: string };

/** The source whose root contains `abs`, or null when no root does. */
export function sourceFor(abs: string, roots: readonly SessionRoot[]): PreviewSource | null {
  for (const r of roots) {
    const mainRel = relUnder(r.path, abs);
    if (mainRel !== null) return { rootId: r.rootId, rootPath: r.path, mainRel };
  }
  return null;
}

/** The pdf on show. */
export interface PreviewDoc {
  source: PreviewSource;
  pdfUrl: string;
  /** Which writing of the pdf it is: a new one opens again. */
  stamp: string;
}

/** The pdf of `source`, by what the session said of its project's `outputs`. */
export function previewOf(
  outputs: SessionProject['outputs'] | undefined,
  source: PreviewSource | null,
): PreviewDoc | null {
  const output = source && outputs?.get(source.mainRel);
  if (!output) return null;
  return { source, pdfUrl: output.path, stamp: `${output.mtimeMs}-${output.bytes}` };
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
