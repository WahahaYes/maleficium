// pdfjs.ts — single pdf.js entry: worker setup + open helpers.
//
// Owns the pdf.js import and exposes the TextLayer constructor for the
// selectable-text overlay. Canvas is paint, DOM spans are the document.
// Where a document's bytes come from (a compiled main file vs a project's file) lives here.
import 'pdfjs-dist/web/pdf_viewer.css';
import { loadPreviewBytes } from './files';
import { mainOf, type ProjectFile } from './projectFile';
import { blob } from './service.tauri';
import type {
  PDFDocumentProxy,
  PDFWorker,
  TextLayer,
  PageViewport,
} from 'pdfjs-dist/types/src/pdf';
import type { TextContent } from 'pdfjs-dist/types/src/display/api';

type PdfJsModule = typeof import('pdfjs-dist/types/src/pdf');

interface PdfJsHandle {
  pdfJs: PdfJsModule;
  TextLayer: TextLayerCtor;
  /** Given to each open: one pdf.js makes for the port refuses opens while it is destroyed. */
  worker: PDFWorker;
  /** Rejects when this handle's worker fails to load. */
  workerFailed: Promise<never>;
}

let cached: PdfJsHandle | null = null;
let inflight: Promise<PdfJsHandle> | null = null;

// A module-worker load failure arrives as a bare 'error' Event with no
// 'ready' ever following, so an open would hang: arm a per-worker
// rejection every open races.
async function loadPdfJs(): Promise<PdfJsHandle> {
  const pdfJs = (await import('pdfjs-dist/legacy/build/pdf.mjs')) as unknown as PdfJsModule;
  const worker = new Worker(new URL('pdfjs-dist/legacy/build/pdf.worker.mjs', import.meta.url), {
    type: 'module',
  });
  let failWorker!: (e: Error) => void;
  const workerFailed: Promise<never> = new Promise<never>((_, reject) => {
    failWorker = reject;
  });
  // Unhandled until an open races it; settled races ignore it after.
  workerFailed.catch(() => {});
  worker.addEventListener(
    'error',
    (e) => {
      // A failed module load fires a bare Event; a runtime error
      // carries a message. Read the property, never the global.
      const message = (e as ErrorEvent).message;
      const detail = typeof message === 'string' && message ? message : 'pdf worker failed to load';
      if (cached?.workerFailed === workerFailed) cached = null;
      worker.terminate();
      failWorker(new Error(`pdf worker failed to load: ${detail}`));
    },
    { once: true },
  );
  return {
    pdfJs,
    TextLayer: pdfJs.TextLayer,
    worker: pdfJs.PDFWorker.create({ port: worker }),
    workerFailed,
  };
}

export async function getPdfJs(): Promise<PdfJsHandle> {
  if (cached) return cached;
  inflight ??= loadPdfJs().then(
    (entry) => {
      cached = entry;
      inflight = null;
      return entry;
    },
    (e) => {
      inflight = null;
      throw e;
    },
  );
  return inflight;
}

export type PdfDoc = PDFDocumentProxy;
export type TextLayerCtor = typeof TextLayer;
export type PdfTextContent = TextContent;
export type PdfViewport = PageViewport;

async function openPdfFromBytes(data: Uint8Array): Promise<PDFDocumentProxy> {
  const { pdfJs, worker, workerFailed } = await getPdfJs();
  const task = pdfJs.getDocument({ data, worker });
  try {
    return await Promise.race([task.promise, workerFailed]);
  } catch (e) {
    // The worker keeps the file of a document that did not open.
    void task.destroy().catch(() => {});
    throw e;
  }
}

/** Open the pdf compiled from `source`, or without a `pdfPath` the pdf that is `source`. */
export async function openPdfSource(
  source: ProjectFile,
  pdfPath: string | null,
): Promise<PDFDocumentProxy> {
  return openPdfFromBytes(
    pdfPath === null
      ? await loadPreviewBytes(source)
      : await blob('outputPdfBytes', mainOf(source)),
  );
}
