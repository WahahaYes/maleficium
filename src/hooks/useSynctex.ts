// useSynctex.ts — forward and inverse SyncTeX between editor and preview.
//
// Owns the caret line, the preview page, and the flash counter. Both
// directions are disabled while a compile runs: an answer would describe the
// document before it.

import { useState } from 'react';
import { useLatest } from './useLatest';
import type { RefObject } from 'react';
import type { EditorViewportHandle } from '../components/EditorViewport';
import { errorText } from '../lib/errorText';
import {
  forward_sync,
  inverse_sync,
  isCrossFileHit,
  shouldTurnPage,
  syncAvailable,
} from '../lib/synctex';
import { fileIn, partsOf, type ProjectFile } from '../lib/projectFile';
import { inOpenProject, workspace } from '../lib/workspace';

export interface UseSynctexDeps {
  /** The main file whose pdf shows; null when none does. */
  source: ProjectFile | null;
  /** A compile of `source` runs. */
  compiling: boolean;
  /** Switch the editor to a file. */
  select: (path: ProjectFile) => Promise<void>;
  viewportRef: RefObject<EditorViewportHandle | null>;
}

export function useSynctex(deps: UseSynctexDeps) {
  const { source, compiling, select, viewportRef } = deps;

  const [currentLine, setCurrentLine] = useState(1);
  const currentLineRef = useLatest(currentLine);
  const [synctexFlash, setSynctexFlash] = useState(0);
  const [pageNumber, setPageNumber] = useState(1);
  const pageNumberRef = useLatest(pageNumber);

  /** Forward query for `file`: the target page, or null after saying why. */
  async function forwardPage(
    source: ProjectFile,
    file: ProjectFile,
    line: number,
  ): Promise<number | null> {
    const result = await forward_sync(source, file, line);
    if (!result.ok) {
      workspace.setStatus(`SyncTeX query failed (${errorText(result.error)})`);
      return null;
    }
    if (result.page == null) {
      workspace.setStatus('SyncTeX: no match for this line');
    }
    return result.page;
  }

  async function handleForwardSync() {
    if (!source) return;
    if (!syncAvailable(source, compiling)) {
      workspace.setStatus('SyncTeX is unavailable while compiling');
      return;
    }
    // The caret may have moved since the last jump: read the live line from
    // the viewport bridge (currentLine only tracks jumps, not caret moves).
    const file = workspace.get().active?.path;
    if (!file) return;
    const liveLine = viewportRef.current?.caretLine() ?? currentLineRef.current;
    if (liveLine !== currentLineRef.current) setCurrentLine(liveLine);
    const target = await forwardPage(source, file, liveLine);
    // Preamble/untagged lines resolve to a same-page rect with no movement:
    // arriving without moving is noise, not navigation — stay silent.
    if (!shouldTurnPage(target, pageNumberRef.current)) return;
    setPageNumber(target);
  }

  async function handleInverseSync(page: number, x: number, y: number) {
    if (!source) return;
    if (!syncAvailable(source, compiling)) {
      workspace.setStatus('SyncTeX is unavailable while compiling');
      return;
    }
    const result = await inverse_sync(source, page, x, y);
    // Another project was opened meanwhile.
    if (!inOpenProject(source)) return;
    if (!result.ok) {
      workspace.setStatus(`SyncTeX query failed (${errorText(result.error)})`);
      return;
    }
    const { line } = result;
    const fileName = workspace.get().active?.path ?? null;
    const hitFile = result.rel ? fileIn(partsOf(source).rootId, result.rel) : null;
    const path = hitFile ?? fileName;
    if (line != null && path) {
      // Jump the owning file when SyncTeX names one (multi-file projects);
      // otherwise reveal the line in the current buffer.
      if (isCrossFileHit(hitFile, fileName)) {
        await select(hitFile);
        // It has said why it could not open, or another file was chosen since.
        if (workspace.get().active?.path !== hitFile) return;
      }
      setCurrentLine(line);
      setSynctexFlash((f) => f + 1);
    } else {
      workspace.setStatus('SyncTeX: no match at this position');
    }
  }

  /** Forward SyncTeX from an editor double-click on `line` of `file`. */
  const forwardSyncLine = (file: ProjectFile, line: number) => {
    if (!source || !syncAvailable(source, compiling)) return;
    if (line !== currentLineRef.current) setCurrentLine(line);
    void forwardPage(source, file, line).then((target) => {
      if (!shouldTurnPage(target, pageNumberRef.current)) return;
      setPageNumber(target);
    });
  };

  return {
    currentLine,
    setCurrentLine,
    synctexFlash,
    pageNumber,
    setPageNumber,
    handleForwardSync,
    forwardSyncLine,
    handleInverseSync,
  };
}
