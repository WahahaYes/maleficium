import type { ReactNode } from 'react';
import Box from '@mui/material/Box';
import IconButton from '@mui/material/IconButton';
import Tooltip from '@mui/material/Tooltip';
import ChevronLeftIcon from '@mui/icons-material/ChevronLeft';
import Pane, { PaneSplitter } from './Pane';
import type { useShellLayout } from '../hooks/useShellLayout';

// The row under the menu bar: side column, its splitter, editor, splitter,
// preview. A collapsed preview leaves a stub holding a show-preview icon button.
export default function WorkArea({
  shell,
  side,
  editor,
  preview,
}: {
  shell: ReturnType<typeof useShellLayout>;
  side: ReactNode;
  editor: ReactNode;
  preview: ReactNode;
}) {
  const { layout, previewVisible, editorVisible } = shell;
  return (
    <Box sx={{ display: 'flex', flex: 1, minHeight: 0, overflowX: 'auto' }}>
      {shell.treeVisible && side}
      {shell.treeVisible ? (
        <PaneSplitter
          label="Resize side column"
          onDrag={shell.dragSide}
          onKeyResize={shell.nudgeSide}
        />
      ) : null}
      {editorVisible ? (
        <Pane label="editor" ratio={previewVisible ? layout.editorRatio : 1}>
          {editor}
        </Pane>
      ) : null}
      {editorVisible && previewVisible ? (
        <PaneSplitter
          label="Resize editor and preview"
          onDrag={shell.dragSplitter}
          onKeyResize={shell.nudgeSplitter}
        />
      ) : null}
      {!previewVisible ? (
        <Box
          sx={{
            width: 36,
            flexShrink: 0,
            display: 'flex',
            alignItems: 'flex-start',
            justifyContent: 'center',
            pt: 1,
          }}
        >
          <Tooltip title="Show preview">
            <IconButton size="small" aria-label="Show preview" onClick={shell.showPreview}>
              <ChevronLeftIcon fontSize="small" />
            </IconButton>
          </Tooltip>
        </Box>
      ) : (
        <Pane label="preview" ratio={editorVisible ? 1 - layout.editorRatio : 1}>
          {preview}
        </Pane>
      )}
    </Box>
  );
}
