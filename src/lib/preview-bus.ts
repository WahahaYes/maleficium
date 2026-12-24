// preview-bus.ts — compile output signal to the preview, and the app's
// requests to it (zoom).
//
// One channel carries the whole signal. The stamp is minted here, so callers
// cannot drift a separate generation counter out of sync with the document.

import { relUnder } from './paths';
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

export interface PreviewDoc {
  /** Desktop: absolute engine-output path. Hosted: an opaque expiring ref. */
  url: string | null;
  /** Monotonic; reopens the preview even when `url` is unchanged. */
  stamp: number;
  /** Stable identity of the source document: `${rootId}:${mainRel}`. */
  docKey: string | null;
  source: PreviewSource | null;
  /** Revision of the source that produced this output, when known. */
  revision: string | null;
}

/** `doc` when it is of the project `rootId`: no project shows another's. */
export function shownIn(doc: PreviewDoc | null, rootId: string | null): PreviewDoc | null {
  return doc?.source && doc.source.rootId === rootId ? doc : null;
}

type Cb = (doc: PreviewDoc) => void;
const set = new Set<Cb>();
let stamp = 0;

export function emitPdf(doc: Omit<PreviewDoc, 'stamp' | 'docKey'>) {
  const docKey = doc.source ? `${doc.source.rootId}:${doc.source.mainRel}` : null;
  const next: PreviewDoc = { ...doc, docKey, stamp: ++stamp };
  set.forEach((cb) => cb(next));
}

export function onPdf(cb: Cb) {
  set.add(cb);
  return () => {
    set.delete(cb);
  };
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
