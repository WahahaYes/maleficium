import { useState, type ComponentProps } from 'react';
import Box from '@mui/material/Box';
import Chip from '@mui/material/Chip';
import Menu from '@mui/material/Menu';
import MenuItem from '@mui/material/MenuItem';
import Typography from '@mui/material/Typography';
import BinaryPreview from './BinaryPreview';
import BufferTabs from './BufferTabs';
import EditorViewport from './EditorViewport';
import { relOf, type ProjectFile } from '../lib/projectFile';

// The editor column: file caption + main-file chip, buffer tabs, the editor
// (or a placeholder for a large or binary file). With no document open it
// shows the given one-line hint, if any, instead.
export default function EditorPane({
  dirty,
  mainTip,
  mainFile,
  mainCandidates,
  onPickMain,
  tabs,
  largeFile,
  previewFile,
  viewport,
  fileName,
  noDocumentHint,
}: {
  /** The document showing; null when none is open. */
  fileName: ProjectFile | null;
  dirty: boolean;
  mainTip: string;
  mainFile: ProjectFile | null;
  mainCandidates: ProjectFile[];
  onPickMain: (path: ProjectFile) => void;
  tabs: Omit<ComponentProps<typeof BufferTabs>, 'active'>;
  largeFile: ProjectFile | null;
  previewFile: ProjectFile | null;
  viewport: Omit<ComponentProps<typeof EditorViewport>, 'filePath'>;
  /** The empty pane's line with no document open; null leaves it blank. */
  noDocumentHint: string | null;
}) {
  // Anchor for the main-file tie-break menu.
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  return (
    <Box
      sx={{ p: 2, display: 'flex', flexDirection: 'column', height: '100%', overflow: 'hidden' }}
    >
      <Box sx={{ display: 'flex', alignItems: 'center', gap: 0.5, mb: 1, minWidth: 0 }}>
        {fileName ? (
          <Typography
            variant="caption"
            noWrap
            sx={{ minWidth: 0, overflow: 'hidden', textOverflow: 'ellipsis' }}
            title={relOf(fileName)}
          >
            {relOf(fileName)}
            {dirty ? ' ●' : ''}
          </Typography>
        ) : null}
        <Chip
          size="small"
          label={`main: ${mainFile ? relOf(mainFile) : '(none)'}`}
          title={mainTip}
          onClick={mainCandidates.length > 1 ? (e) => setAnchor(e.currentTarget) : undefined}
          sx={{ height: 18, maxWidth: 220 }}
        />
        {mainCandidates.length > 1 ? (
          <Menu
            open={anchor != null}
            anchorEl={anchor}
            onClose={() => setAnchor(null)}
            slotProps={{ list: { 'aria-label': 'Choose main file' } }}
          >
            {mainCandidates.map((c) => (
              <MenuItem
                key={c}
                selected={c === mainFile}
                onClick={() => {
                  setAnchor(null);
                  onPickMain(c);
                }}
              >
                <Typography variant="body2" noWrap>
                  {relOf(c)}
                </Typography>
              </MenuItem>
            ))}
          </Menu>
        ) : null}
      </Box>
      {fileName ? <BufferTabs {...tabs} active={fileName} /> : null}
      {!fileName ? (
        noDocumentHint ? (
          <Typography variant="body2" color="text.secondary" sx={{ mt: 1 }}>
            {noDocumentHint}
          </Typography>
        ) : null
      ) : largeFile ? (
        <Typography variant="body2" sx={{ mt: 1 }}>
          Large file — not loaded into the editor ({relOf(largeFile)}). Open externally to edit.
        </Typography>
      ) : previewFile ? (
        <Box
          sx={{
            flex: 1,
            minHeight: 0,
            display: 'flex',
            flexDirection: 'column',
            overflow: 'hidden',
          }}
        >
          <BinaryPreview key={previewFile} path={previewFile} />
        </Box>
      ) : (
        <Box sx={{ flex: 1, overflow: 'auto' }}>
          <EditorViewport {...viewport} filePath={fileName} />
        </Box>
      )}
    </Box>
  );
}
