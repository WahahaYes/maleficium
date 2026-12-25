// useSynctex.ts — forward and inverse SyncTeX between editor and preview.
//
// Owns the caret line, the preview page, and the flash counter. Both
// directions are disabled while a compile runs: the .synctex.gz is being
// rewritten, so any answer would describe the previous document.

import { useState } from 'react';
import { useLatest } from './useLatest';
import type { RefObject } from 'react';
import type { EditorViewportHandle } from '../components/EditorViewport';
import type { CompilePhase } from './useCompile';
import { errorText } from '../lib/errorText';
import type { PreviewSource } from '../lib/preview-bus';
import {
  forward_sync,
  inverse_sync,
  isCrossFileHit,
  relTo,
  shouldTurnPage,
  syncAvailable,
} from '../lib/synctex';
import { joinPath } from '../lib/paths';
import { workspace } from '../lib/workspace';

export interface UseSynctexDeps {
  pdfUrl: string | null;
  /** The main file behind the shown pdf; null when it has no session root. */
  source: PreviewSource | null;
  compilePhase: CompilePhase;
  /** Switch the editor to a file. */
  select: (path: string) => Promise<void>;
  viewportRef: RefObject<EditorViewportHandle | null>;
}

export function useSynctex(deps: UseSynctexDeps) {
  const { pdfUrl, source, compilePhase, select, viewportRef } = deps;

  const [currentLine, setCurrentLine] = useState(1);
  const currentLineRef = useLatest(currentLine);
  const [synctexFlash, setSynctexFlash] = useState(0);
  const [pageNumber, setPageNumber] = useState(1);
  const pageNumberRef = useLatest(pageNumber);

  /** Forward query for `file`: the target page, or null after saying why. */
  async function forwardPage(file: string, line: number): Promise<number | null> {
    const texRel = source ? relTo(source.rootPath, file) : null;
    if (!source || !texRel) {
      workspace.setStatus('SyncTeX: source is outside the project');
      return null;
    }
    const result = await forward_sync(source.rootId, source.mainRel, texRel, line);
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
    if (!pdfUrl) return;
    if (!syncAvailable(pdfUrl, compilePhase === 'compiling')) {
      workspace.setStatus('SyncTeX is unavailable while compiling');
      return;
    }
    // The caret may have moved since the last jump: read the live line from
    // the viewport bridge (currentLine only tracks jumps, not caret moves).
    const file = workspace.get().active?.path;
    if (!file) return;
    const liveLine = viewportRef.current?.caretLine() ?? currentLineRef.current;
    if (liveLine !== currentLineRef.current) setCurrentLine(liveLine);
    const target = await forwardPage(file, liveLine);
    // Preamble/untagged lines resolve to a same-page rect with no movement:
    // arriving without moving is noise, not navigation — stay silent.
    if (!shouldTurnPage(target, pageNumberRef.current)) return;
    setPageNumber(target);
  }

  async function handleInverseSync(page: number, x: number, y: number) {
    if (!pdfUrl) return;
    if (!syncAvailable(pdfUrl, compilePhase === 'compiling')) {
      workspace.setStatus('SyncTeX is unavailable while compiling');
      return;
    }
    if (!source) {
      workspace.setStatus('SyncTeX: output is outside the project');
      return;
    }
    const result = await inverse_sync(source.rootId, source.mainRel, page, x, y);
    // Another project was opened meanwhile.
    if (source.rootId !== workspace.get().project?.rootId) return;
    if (!result.ok) {
      workspace.setStatus(`SyncTeX query failed (${errorText(result.error)})`);
      return;
    }
    const { line } = result;
    const fileName = workspace.get().active?.path ?? null;
    const hitFile = result.relPath ? joinPath(source.rootPath, result.relPath) : null;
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
  const forwardSyncLine = (file: string, line: number) => {
    if (!pdfUrl || !syncAvailable(pdfUrl, compilePhase === 'compiling')) return;
    if (line !== currentLineRef.current) setCurrentLine(line);
    void forwardPage(file, line).then((target) => {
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
