// project-index.tauri.ts — desktop implementation of the project index seam:
// the Rust core over the operation contract.

import { request } from './core-request.tauri';
import type { ProjectIndexProvider } from './project-index';

export const desktopProjectIndex: ProjectIndexProvider = {
  open: (rootId) => request('indexOpen', { rootId }),
  watched: (rootId, watched) => request('indexWatched', { rootId, watched }).then(() => undefined),
  touch: (rootId, paths) => request('indexTouch', { rootId, paths }).then(() => undefined),
  overlay: (rootId, rel, text) =>
    request('indexOverlay', { rootId, rel, text }).then(() => undefined),
  search: (rootId, query, mainRel) => request('searchText', { rootId, query, mainRel, max: 1000 }),
  findFiles: (rootId, name) => request('searchFiles', { rootId, name, max: null }),
  rank: (query, items) => request('fuzzyRank', { query, items, max: null }),
  definitionAt: (rootId, rel, place, mainRel) =>
    request('definitionAt', { rootId, rel, ...place, mainRel }),
  macros: (rootId) => request('macros', { rootId }),
  replacePreview: (rootId, query, replacement, mainRel) =>
    request('replacePreview', { rootId, query, replacement, mainRel }),
  replaceApply: (rootId, token, keepOpen) => request('replaceApply', { rootId, token, keepOpen }),
  replaceUndo: (rootId, batch, keepOpen) => request('replaceUndo', { rootId, batch, keepOpen }),
};
