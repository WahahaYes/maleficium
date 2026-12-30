// PreviewToolbar.tsx — pages, the jump from the source, and zoom of a PDF.
//
// Wraps onto a second row in a narrow pane rather than clipping controls.

import Toolbar from '@mui/material/Toolbar';
import ButtonGroup from '@mui/material/ButtonGroup';
import Button from '@mui/material/Button';
import IconButton from '@mui/material/IconButton';
import TextField from '@mui/material/TextField';
import { useState } from 'react';
import NavigateBeforeIcon from '@mui/icons-material/NavigateBefore';
import NavigateNextIcon from '@mui/icons-material/NavigateNext';
import SyncIcon from '@mui/icons-material/Sync';
import ZoomInIcon from '@mui/icons-material/ZoomIn';
import ZoomOutIcon from '@mui/icons-material/ZoomOut';
import Menu from '@mui/material/Menu';
import MenuItem from '@mui/material/MenuItem';
import type { PDFViewer } from 'pdfjs-dist/legacy/web/pdf_viewer.mjs';
import { chordOf } from '../lib/keymap';
import { goToPage, stepPage, zoomPdf, type Zoom } from '../lib/pdfView';
import type { ProjectFile } from '../lib/projectFile';

export default function PreviewToolbar({
  file,
  viewer,
  page,
  zoom,
  onSync,
  syncDisabled,
}: {
  file: ProjectFile;
  viewer: PDFViewer | null;
  page: number;
  zoom: string;
  onSync?: () => void;
  syncDisabled?: boolean;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  const [zoomMenu, setZoomMenu] = useState<HTMLElement | null>(null);
  const pages = viewer?.pagesCount ?? 1;
  const goTo = (n: number) => viewer && goToPage(viewer, Math.min(pages, Math.max(1, n)));
  const commitDraft = () => {
    const n = parseInt(draft ?? '', 10);
    setDraft(null);
    if (n) goTo(n);
  };
  const zoomTo = (to: Zoom) => {
    setZoomMenu(null);
    zoomPdf(to, file);
  };
  return (
    <Toolbar
      disableGutters
      variant="dense"
      sx={{ gap: 1, rowGap: 0.5, minHeight: 40, flexWrap: 'wrap', py: 0.5 }}
    >
      <ButtonGroup size="small">
        <Button
          aria-label="Previous page"
          onClick={() => viewer && stepPage(viewer, -1)}
          disabled={page <= 1}
        >
          <NavigateBeforeIcon fontSize="small" />
        </Button>
        <Button disabled aria-label={`Page ${page} of ${pages}`}>
          {page} / {pages}
        </Button>
        <Button
          aria-label="Next page"
          onClick={() => viewer && stepPage(viewer, 1)}
          disabled={page >= pages}
        >
          <NavigateNextIcon fontSize="small" />
        </Button>
      </ButtonGroup>
      <TextField
        size="small"
        value={draft ?? String(page)}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={commitDraft}
        onKeyDown={(e) => {
          if (e.key === 'Enter') commitDraft();
        }}
        sx={{ width: 72 }}
        slotProps={{ htmlInput: { 'aria-label': 'Go to page', inputMode: 'numeric' } }}
      />
      {onSync ? (
        <IconButton
          size="small"
          aria-label="SyncTeX to cursor"
          title="SyncTeX to cursor"
          disabled={syncDisabled}
          onClick={onSync}
        >
          <SyncIcon fontSize="small" />
        </IconButton>
      ) : null}
      <ButtonGroup size="small" sx={{ ml: 'auto' }}>
        <Button
          aria-label="Zoom out"
          title={`Zoom out (${chordOf('view.zoom-out')})`}
          onClick={() => zoomTo('out')}
        >
          <ZoomOutIcon fontSize="small" />
        </Button>
        <Button
          aria-label="Zoom"
          title="Zoom"
          onClick={(e) => setZoomMenu(e.currentTarget)}
          sx={{ textTransform: 'none', minWidth: 72 }}
        >
          {zoom}
        </Button>
        <Button
          aria-label="Zoom in"
          title={`Zoom in (${chordOf('view.zoom-in')})`}
          onClick={() => zoomTo('in')}
        >
          <ZoomInIcon fontSize="small" />
        </Button>
      </ButtonGroup>
      <Menu anchorEl={zoomMenu} open={zoomMenu != null} onClose={() => setZoomMenu(null)}>
        <MenuItem onClick={() => zoomTo('page-width')}>Fit width</MenuItem>
        <MenuItem onClick={() => zoomTo('page-fit')}>Fit page</MenuItem>
      </Menu>
    </Toolbar>
  );
}
