// useSynctex.ts — jumps between the source and the PDF.
//
// None while a compile runs: an answer would describe the PDF before it.

import { useState, type RefObject } from 'react';
import type { EditorViewportHandle } from '../components/EditorViewport';
import { errorText } from '../lib/errorText';
import { openFile } from '../lib/files';
import { showPage } from '../lib/pdfView';
import { fileIn, mainOf, partsOf, relOf, type ProjectFile } from '../lib/projectFile';
import { request } from '../lib/service.tauri';
import { tell } from '../lib/tell';
import { inOpenProject, workspace } from '../lib/workspace';

interface UseSynctexDeps {
  /** The main file whose pdf shows; null when none does. */
  source: ProjectFile | null;
  /** A compile of `source` runs. */
  compiling: boolean;
  viewportRef: RefObject<EditorViewportHandle | null>;
}

const failed = (e: unknown) => tell(`SyncTeX failed: ${errorText(e)}`);

export function useSynctex({ source, compiling, viewportRef }: UseSynctexDeps) {
  const [currentLine, setCurrentLine] = useState(1);
  const [synctexFlash, setSynctexFlash] = useState(0);

  /** Show the page of `line` of `file`. `asked` tells when it has none. */
  async function forward(file: ProjectFile, line: number, asked: boolean) {
    if (!source || compiling) return;
    setCurrentLine(line);
    try {
      const at = { ...mainOf(source), texRel: relOf(file), line };
      const { page } = await request('syncForward', at);
      if (page !== null) showPage(source, page);
      else if (asked) tell('This line has no place in the PDF');
    } catch (e) {
      failed(e);
    }
  }

  /** Show the source of a point on a page. */
  async function inverse(page: number, x: number, y: number) {
    if (!source || compiling) return;
    try {
      const { rel, line } = await request('syncInverse', { ...mainOf(source), page, x, y });
      // Another project was opened meanwhile.
      if (line === null || !inOpenProject(source)) return;
      const active = workspace.get().active?.path;
      const hit = rel ? fileIn(partsOf(source).rootId, rel) : active;
      if (hit && hit !== active) await openFile(hit);
      // It has said why it could not open, or another file was chosen since.
      if (!hit || workspace.get().active?.path !== hit) return;
      setCurrentLine(line);
      setSynctexFlash((f) => f + 1);
    } catch (e) {
      failed(e);
    }
  }

  return {
    currentLine,
    setCurrentLine,
    synctexFlash,
    handleForwardSync: () => {
      const file = workspace.get().active?.path;
      if (file) void forward(file, viewportRef.current?.caretLine() ?? currentLine, true);
    },
    forwardSyncLine: (file: ProjectFile, line: number) => void forward(file, line, false),
    handleInverseSync: inverse,
  };
}
