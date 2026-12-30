// The preview column: PDF and Article tabs sharing one pane. The tab row ends
// with the icon button that hides the column.
//
// The Article tab shows the page of the same paper as the PDF, in a sandboxed
// frame.

import { useState } from 'react';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import IconButton from '@mui/material/IconButton';
import Tooltip from '@mui/material/Tooltip';
import Tab from '@mui/material/Tab';
import Tabs from '@mui/material/Tabs';
import ChevronRightIcon from '@mui/icons-material/ChevronRight';
import Typography from '@mui/material/Typography';
import { chordOf } from '../lib/keymap';
import type { ProjectFile } from '../lib/projectFile';
import Preview, { type PreviewProps } from './Preview';
import ArticleView from './ArticleView';

type PreviewTab = 'pdf' | 'article';

interface PreviewPaneProps extends Omit<PreviewProps, 'file'> {
  /** The main file whose PDF shows; null without one. */
  source: ProjectFile | null;
  /** The project has a main file to compile. */
  canCompile: boolean;
  /** Opens the page of the Article tab in the browser. */
  onOpenInBrowser: () => void;
  /** Collapses the preview column. */
  onHide: () => void;
}

/** Narrower, the tabs give up their padding. */
const NARROW = '@container (max-width: 250px)';
const TAB_SX = { minHeight: 36, py: 0.5, [NARROW]: { minWidth: 0, px: 0.5 } };

export default function PreviewPane({
  source,
  canCompile,
  onOpenInBrowser,
  onHide,
  ...pdf
}: PreviewPaneProps) {
  const [tab, setTab] = useState<PreviewTab>('pdf');

  return (
    <Box
      sx={{
        display: 'flex',
        flexDirection: 'column',
        height: '100%',
        minHeight: 0,
        overflow: 'hidden',
      }}
    >
      <Box
        sx={{
          containerType: 'inline-size',
          flexShrink: 0,
          display: 'flex',
          flexWrap: 'wrap',
          alignItems: 'center',
          columnGap: 1,
        }}
      >
        <Tabs
          aria-label="Preview type"
          value={tab}
          onChange={(_, v: PreviewTab) => setTab(v)}
          sx={{ minHeight: 36 }}
        >
          <Tab label="PDF" value="pdf" sx={TAB_SX} />
          <Tab label="Article" value="article" sx={TAB_SX} />
        </Tabs>
        {tab === 'article' ? (
          <Button
            size="small"
            sx={{ ml: 'auto', whiteSpace: 'nowrap' }}
            disabled={!source}
            onClick={onOpenInBrowser}
          >
            Open in Browser
          </Button>
        ) : null}
        <Tooltip title="Hide preview">
          <IconButton
            size="small"
            aria-label="Hide preview"
            onClick={onHide}
            sx={{ ml: tab === 'article' ? 0 : 'auto' }}
          >
            <ChevronRightIcon fontSize="small" />
          </IconButton>
        </Tooltip>
      </Box>
      {tab === 'article' ? (
        <ArticleView source={source} pdfPath={pdf.pdfPath} />
      ) : source ? (
        <Preview key={source} file={source} {...pdf} />
      ) : (
        <Typography color="text.secondary" align="center" sx={{ m: 'auto' }}>
          {canCompile
            ? `No PDF yet. Compile with ${chordOf('tools.compile')}.`
            : 'No main file yet. Open a .tex file and choose File → Set as Main File.'}
        </Typography>
      )}
    </Box>
  );
}
