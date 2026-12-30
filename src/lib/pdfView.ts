// pdfView.ts — the PDFs on show, each in a pdf.js viewer of its own.
//
// The viewer owns the page, the zoom, the scroll place and the pixels of its
// PDF. A new PDF of the same file is laid out unseen over the one on show, at
// the same place and zoom, and takes over once what is in view is drawn.

import 'pdfjs-dist/legacy/web/pdf_viewer.css';
import workerSrc from 'pdfjs-dist/legacy/build/pdf.worker.min.mjs?url';
import type { PDFViewer } from 'pdfjs-dist/legacy/web/pdf_viewer.mjs';
import { readPref, writePref } from './prefs';
import { mainOf, partsOf, type ProjectFile } from './projectFile';
import { blob } from './service.tauri';

/**
 * The page at the top of the view, its point at the top left in PDF points from
 * the page's left and top, or none for its top, and the page whose size the fit
 * zooms go by.
 */
type Place = { page: number; at?: { left: number; top: number }; fitted: number };

/** The same point as pdf.js tells it: `top` counts from the bottom of the page. */
type Location = { pageNumber: number; left: number; top: number };

const START: Place = { page: 1, fitted: 1 };
/** Where each PDF was last read. */
const places = new Map<ProjectFile, Place>();
const placeOf = (file: ProjectFile): Place => places.get(file) ?? START;

/** The PDFs on show. */
const shown = new Map<ProjectFile, { viewer: PDFViewer; close: () => void }>();

/** The zoom last set, for the next PDF: `page-width`, `page-fit` or a scale. */
let lastZoom = readPref('previewZoom') ?? '';
if (lastZoom !== 'page-fit' && !(Number(lastZoom) > 0)) lastZoom = 'page-width';

/** How long a zoom rests before the pages are drawn at it, in ms. */
const REST = 150;

export type Zoom = 'in' | 'out' | 'page-width' | 'page-fit';

/** Zoom the PDF of `file`, or else every PDF on show. A step goes to the next 10%. */
export function zoomPdf(to: Zoom, file?: ProjectFile) {
  for (const [each, { viewer }] of shown) {
    if (file && file !== each) continue;
    if (to === 'in' || to === 'out') {
      const tenths = viewer.currentScale * 10;
      const next =
        to === 'in'
          ? Math.min(40, Math.floor(tenths + 1.001))
          : Math.max(2.5, Math.ceil(tenths - 1.001));
      viewer.updateScale({ scaleFactor: next / tenths, drawingDelay: REST });
    } else {
      places.set(each, { ...placeOf(each), fitted: viewer.currentPageNumber });
      viewer.currentScaleValue = to;
    }
    lastZoom = viewer.currentScaleValue;
    writePref('previewZoom', lastZoom);
  }
}

export function zoomLabel({ currentScale, currentScaleValue }: PDFViewer): string {
  const percent = `${Math.round(currentScale * 100)}%`;
  const fit = { 'page-width': 'Fit width', 'page-fit': 'Fit page' }[currentScaleValue];
  return fit ? `${fit} (${percent})` : percent;
}

/** Show the top of a page, unless it is the page in view. A PDF not on show opens there. */
export function showPage(file: ProjectFile, page: number) {
  const viewer = shown.get(file)?.viewer;
  if (!viewer) places.set(file, { ...placeOf(file), page, at: undefined });
  else if (viewer.currentPageNumber !== page) goToPage(viewer, page);
}

/** Go to the top of a page, without moving sideways. */
export function goToPage(viewer: PDFViewer, page: number) {
  const { scrollLeft } = viewer.container;
  viewer.currentPageNumber = page;
  viewer.container.scrollLeft = scrollLeft;
}

/**
 * Go one page on or back: from the page at the top of the view, where it starts
 * there, since the page in view can be the one below it.
 */
export function stepPage(viewer: PDFViewer, by: 1 | -1) {
  const { container, currentPageNumber } = viewer;
  const starts = [...container.querySelectorAll<HTMLElement>('.page')].map(
    (page) => page.offsetTop,
  );
  const top = starts.findIndex((start) => Math.abs(start - container.scrollTop) < 5) + 1;
  const page = (top || currentPageNumber) + by;
  if (page > 0 && page <= viewer.pagesCount) goToPage(viewer, page);
}

export function closePdf(file: ProjectFile) {
  shown.get(file)?.close();
  shown.delete(file);
}

let pdfJs: ReturnType<typeof loadPdfJs> | undefined;

async function loadPdfJs() {
  const api = await import('pdfjs-dist/legacy/build/pdf.mjs');
  api.GlobalWorkerOptions.workerSrc = workerSrc;
  // It takes pdf.js from the global that the import above sets.
  const viewer = await import('pdfjs-dist/legacy/web/pdf_viewer.mjs');
  // One worker for all PDFs: WebKit keeps the video memory of the pictures of one that ends.
  return { ...api, ...viewer, worker: new api.PDFWorker() };
}

/**
 * Open the PDF compiled from `file`, or `file` itself, in `host`. `onView` hears
 * of every change of its view once it shows. Gives the way to stop the opening.
 */
export function openPdf(
  host: HTMLElement,
  file: ProjectFile,
  compiled: boolean,
  onView: (viewer: PDFViewer) => void,
  onFail: (e: unknown) => void,
): () => void {
  const closing = new AbortController();
  const { signal } = closing;
  const container = document.createElement('div');
  container.style.visibility = 'hidden';
  container.tabIndex = 0;
  const pages = document.createElement('div');
  pages.className = 'pdfViewer';
  container.append(pages);
  host.append(container);
  signal.addEventListener('abort', () => container.remove());

  const open = async () => {
    const [js, data] = await Promise.all([
      (pdfJs ??= loadPdfJs()),
      compiled ? blob('outputPdfBytes', mainOf(file)) : blob('fileReadBytes', partsOf(file)),
    ]);
    signal.throwIfAborted();
    const loading = js.getDocument({ data, worker: js.worker });
    signal.addEventListener('abort', () => void loading.destroy());
    const pdf = await loading.promise;
    signal.throwIfAborted();

    const eventBus = new js.EventBus();
    const viewer = new js.PDFViewer({
      container,
      eventBus,
      annotationMode: js.AnnotationMode.ENABLE,
      annotationEditorMode: js.AnnotationEditorType.DISABLE,
      enableAutoLinking: false,
      removePageBorders: true,
    });
    const resized = new ResizeObserver(() => {
      // No zoom fits a page in a view without a height.
      if (!container.clientHeight) return;
      if (Number.isNaN(Number(viewer.currentScaleValue))) settle();
      viewer.update();
    });
    signal.addEventListener('abort', () => {
      resized.disconnect();
      viewer.setDocument(null);
    });

    const zoom = () => shown.get(file)?.viewer.currentScaleValue ?? lastZoom;
    let sizes: { height: number }[] = [];
    const heightOf = (page: number) => sizes[page - 1]?.height ?? 0;
    /** Take on the zoom, or a new size of the pane, and go to the place. */
    const settle = () => {
      const { page, at, fitted } = placeOf(file);
      viewer.currentPageNumber = Math.min(fitted, pdf.numPages);
      viewer.currentScaleValue = zoom();
      const pageNumber = Math.min(page, pdf.numPages);
      const top = at && heightOf(pageNumber) - at.top;
      viewer.scrollPageIntoView({
        pageNumber,
        destArray: at && [null, { name: 'XYZ' }, at.left, top, null],
        allowNegativeOffset: true,
      });
    };

    /** The scale each page was last drawn at. */
    const drawn = new Map<number, number>();
    const show = () => {
      settle();
      const view = container.getBoundingClientRect();
      const inView = [...pages.children].filter((page) => {
        const { top, bottom } = page.getBoundingClientRect();
        return bottom > view.top + 1 && top < view.bottom - 1;
      });
      const isDrawn = (page: Element) => drawn.get(pageNumberOf(page)) === viewer.currentScale;
      // A damaged page is never drawn.
      if (viewer.pageViewsReady && !inView.every(isDrawn)) return;
      eventBus.off('pagerendered', show);
      const focused = shown.get(file)?.viewer.containsElement(document.activeElement);
      closePdf(file);
      shown.set(file, { viewer, close: () => closing.abort() });
      container.style.visibility = '';
      if (focused) container.focus({ preventScroll: true });
      const moved = () => onView(viewer);
      eventBus.on('updateviewarea', ({ location }: { location: Location }) => {
        const { pageNumber: page, left, top } = location;
        places.set(file, { ...placeOf(file), page, at: { left, top: heightOf(page) - top } });
        moved();
      });
      // Neither comes with a move of the view when there is nothing to scroll.
      eventBus.on('pagechanging', moved);
      eventBus.on('scalechanging', moved);
      resized.observe(container);
      moved();
    };

    eventBus.on('pagesinit', () => {
      viewer.currentScaleValue = zoom();
      viewer.currentPageNumber = Math.min(placeOf(file).page, pdf.numPages);
    });
    eventBus.on('pagerendered', ({ pageNumber }: { pageNumber: number }) =>
      drawn.set(pageNumber, viewer.currentScale),
    );
    // The view is one stop of the Tab key, and not each page drawn.
    eventBus.on('textlayerrendered', () => {
      for (const layer of pages.querySelectorAll('.textLayer')) layer.removeAttribute('tabindex');
    });
    viewer.setDocument(pdf);
    await viewer.pagesPromise;
    if (viewer.pageViewsReady) sizes = viewer.getPagesOverview();
    eventBus.on('pagerendered', show);
    show();
  };

  open().catch((e: unknown) => {
    if (signal.aborted) return;
    closing.abort();
    onFail(e);
  });
  return () => {
    if (container.style.visibility) closing.abort();
  };
}

const pageNumberOf = (page: Element): number => Number(page.getAttribute('data-page-number'));

/** The page at a click, and the click's place on it in PDF points from its top left. */
export async function clickedPoint(viewer: PDFViewer, { target, clientX, clientY }: MouseEvent) {
  const div = target instanceof Element && target.closest('.page');
  if (!div || !viewer.pdfDocument) return null;
  const { left, top } = div.getBoundingClientRect();
  const scale = (viewer.currentScale * 96) / 72;
  const pageNumber = pageNumberOf(div);
  const page = await viewer.pdfDocument.getPage(pageNumber);
  const [x, y] = page.getViewport({ scale }).convertToPdfPoint(clientX - left, clientY - top);
  const [x0, , , y1] = page.view;
  return { div, page: pageNumber, x: Math.round(x - x0), y: Math.round(y1 - y) };
}
