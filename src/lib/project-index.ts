// project-index.ts — the project index seam: every file of the open project,
// its text, and its symbols, held by the service.
//
// The app builds it on open, reports watcher batches, and lays unsaved
// buffers over it, so search and navigation read what the user sees.

import type { DefinitionAtParams, ReplaceUndone } from './generated/api';
import type {
  FileMatch,
  Lookup,
  ProjectMacro,
  Query,
  Ranked,
  ReplaceApplied,
  ReplacePreview,
  SearchResult,
} from './generated/index';

export type {
  FileMatch,
  Lookup,
  ProjectMacro,
  Query,
  Ranked,
  ReplaceApplied,
  ReplacePreview,
  SearchResult,
};

/** A place in the editor: a 1-based line and a UTF-16 column of `text`, the buffer's text. */
export type EditorPlace = Pick<DefinitionAtParams, 'line' | 'col'> & { text: string };

export interface ProjectIndexProvider {
  /** Build the index now (dropping this window's overlays); resolves to the files listed. */
  open(rootId: string): Promise<number>;
  /** A watcher now reports this root's changes (or stopped). */
  watched(rootId: string, watched: boolean): Promise<void>;
  /** One watcher batch of absolute paths. */
  touch(rootId: string, paths: string[]): Promise<void>;
  /** Lay unsaved text over a root-relative file; null lifts it. */
  bufferSync(rootId: string, rel: string, text: string | null): Promise<void>;
  /** Search every text file; files of `mainRel`'s document rank first. */
  search(rootId: string, query: Query, mainRel: string | null): Promise<SearchResult>;
  /** Files matching a fuzzy name, best first. */
  findFiles(rootId: string, name: string): Promise<FileMatch[]>;
  /**
   * What `place` of the root-relative file refers to and where it is defined;
   * null when nothing sits there.
   */
  definitionAt(
    rootId: string,
    rel: string,
    place: EditorPlace,
    mainRel: string | null,
  ): Promise<Lookup | null>;
  /** Every macro the project defines, by name (for the math preview). */
  macros(rootId: string): Promise<ProjectMacro[]>;
  /** Rank any list of names by the finder's fuzzy score, best first. */
  rank(query: string, items: string[]): Promise<Ranked[]>;
  /** Plan replacing every match; writes nothing. */
  replacePreview(
    rootId: string,
    query: Query,
    replacement: string,
    mainRel: string | null,
  ): Promise<ReplacePreview>;
  /**
   * Apply a plan by token. Files in `keepOpen` (open buffers) are not
   * written; their new text comes back in `edits`.
   */
  replaceApply(rootId: string, token: string, keepOpen: string[]): Promise<ReplaceApplied>;
  /**
   * Undo a replace by its batch. Files in `keepOpen` are not written; their
   * prior text comes back in `edits`.
   */
  replaceUndo(rootId: string, batch: string, keepOpen: string[]): Promise<ReplaceUndone>;
}

let impl: ProjectIndexProvider | null = null;

/** Register the platform implementation. Called once at boot. */
export function setProjectIndex(next: ProjectIndexProvider) {
  impl = next;
}

export function projectIndex(): ProjectIndexProvider {
  if (!impl) throw new Error('project index not configured');
  return impl;
}

/**
 * The overlay changes that bring the index in line with the buffers: text
 * for each dirty buffer whose value differs from what was sent, null for
 * each sent overlay whose buffer is clean or gone. Pure.
 */
export function overlayDelta(
  sent: ReadonlyMap<string, string>,
  dirty: ReadonlyMap<string, string>,
): Array<[string, string | null]> {
  const out: Array<[string, string | null]> = [];
  for (const [rel, text] of dirty) if (sent.get(rel) !== text) out.push([rel, text]);
  for (const rel of sent.keys()) if (!dirty.has(rel)) out.push([rel, null]);
  return out;
}
