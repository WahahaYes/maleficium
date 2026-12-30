// Preview.tsx — a PDF with its toolbar: the one compiled from a main file, or
// a PDF of the project itself.

import { useEffect, useRef, useState, type MouseEvent } from 'react';
import Box from '@mui/material/Box';
import Typography from '@mui/material/Typography';
import type { PDFViewer } from 'pdfjs-dist/legacy/web/pdf_viewer.mjs';
import { clickedPoint, closePdf, openPdf, zoomLabel } from '../lib/pdfView';
import type { ProjectFile } from '../lib/projectFile';
import { tell } from '../lib/tell';
import PreviewToolbar from './PreviewToolbar';

export interface PreviewProps {
  file: ProjectFile;
  /** The path of the PDF compiled from `file`: another one opens it again. Null shows `file` itself. */
  pdfPath: string | null;
  onSync?: () => void;
  /** A click at a point of a page, in PDF points from its top left. */
  onInverse?: (page: number, x: number, y: number) => void;
  /** A compile runs. */
  syncDisabled?: boolean;
}

export default function Preview({ file, pdfPath, onSync, onInverse, syncDisabled }: PreviewProps) {
  const host = useRef<HTMLDivElement>(null);
  const [viewer, setViewer] = useState<PDFViewer | null>(null);
  const [page, setPage] = useState(1);
  const [zoom, setZoom] = useState('');
  const [text, setText] = useState('Loading…');

  useEffect(
    () =>
      openPdf(
        host.current!,
        file,
        pdfPath !== null,
        (viewer) => {
          setViewer(viewer);
          setPage(viewer.currentPageNumber);
          setZoom(zoomLabel(viewer));
          setText('');
        },
        (e) => {
          const failure = `The PDF did not load: ${String(e)}`;
          closePdf(file);
          setViewer(null);
          setText(failure);
          tell(failure);
        },
      ),
    [file, pdfPath],
  );
  useEffect(() => () => closePdf(file), [file]);

  const inverse = async (e: MouseEvent) => {
    // The end of a selection is no click.
    if (!viewer || !window.getSelection()?.isCollapsed) return;
    const hit = await clickedPoint(viewer, e.nativeEvent);
    if (!hit) return;
    hit.div.animate({ outline: ['3px solid var(--syn-hit)', '3px solid transparent'] }, 450);
    onInverse?.(hit.page, hit.x, hit.y);
  };

  return (
    <Box sx={{ display: 'flex', flexDirection: 'column', flex: 1, minHeight: 0 }}>
      <PreviewToolbar {...{ file, viewer, page, zoom, onSync, syncDisabled }} />
      {text ? (
        <Typography color={text === 'Loading…' ? 'text.secondary' : 'error'} sx={{ p: 1 }}>
          {text}
        </Typography>
      ) : null}
      <Box
        ref={host}
        onClick={onInverse && !syncDisabled ? (e) => void inverse(e) : undefined}
        title={
          onInverse &&
          (syncDisabled ? 'SyncTeX unavailable while compiling' : 'Click for inverse SyncTeX')
        }
        sx={(theme) => ({
          position: 'relative',
          flex: 1,
          minHeight: 0,
          '& > div': {
            position: 'absolute',
            inset: '0 8px',
            overflow: 'auto',
            outline: 'none',
            // Once for the view: a filter on each page takes many times the video memory.
            filter: theme.preview.pageFilter,
          },
          // Over the pages, which cover an outline of the view itself.
          '&:has(> :focus-visible)::after': {
            content: '""',
            position: 'absolute',
            inset: '0 8px',
            border: `2px solid ${theme.palette.primary.main}`,
            pointerEvents: 'none',
          },
          '& .pdfViewer': { '--page-bg-color': theme.palette.action.selected },
          // Links are drawn but not followed: a click goes to the source.
          '& .annotationLayer': { display: 'none' },
        })}
      />
    </Box>
  );
}
