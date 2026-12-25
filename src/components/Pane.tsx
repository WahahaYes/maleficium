// Pane.tsx — split wrapper (CSS split, no custom widget library).
//
// The ratio is a scalar (0..1); resizing never grows content layers.

import Box from '@mui/material/Box';
import Divider from '@mui/material/Divider';
import { type ReactNode, useRef } from 'react';

export interface PaneProps {
  children: ReactNode;
  ratio: number;
  label: string;
}

export function PaneSplitter({
  onDrag,
  onKeyResize,
  label,
  horizontal = false,
}: {
  /** Moved right, or down for a horizontal one. */
  onDrag: (by: number) => void;
  onKeyResize?: (dir: 1 | -1) => void;
  label?: string;
  /** Lies between a pane and the one below it. */
  horizontal?: boolean;
}) {
  const start = useRef(0);
  const orientation = horizontal ? 'horizontal' : 'vertical';
  const [back, on] = horizontal ? ['ArrowUp', 'ArrowDown'] : ['ArrowLeft', 'ArrowRight'];
  const at = (e: { clientX: number; clientY: number }) => (horizontal ? e.clientY : e.clientX);
  return (
    <Divider
      orientation={orientation}
      flexItem
      role="separator"
      aria-orientation={orientation}
      aria-label={label ?? 'Resize panes'}
      tabIndex={0}
      onKeyDown={(e) => {
        if (!onKeyResize) return;
        if (e.key === back) {
          e.preventDefault();
          onKeyResize(-1);
        } else if (e.key === on) {
          e.preventDefault();
          onKeyResize(1);
        }
      }}
      sx={{
        ...(horizontal
          ? { cursor: 'row-resize', height: 8, flexShrink: 0 }
          : { cursor: 'col-resize', width: 8 }),
        '&:hover': { backgroundColor: 'action.hover' },
        '&:focus-visible': { backgroundColor: 'action.selected' },
      }}
      onMouseDown={(e) => {
        // A drag selects no text; the splitter still takes the focus.
        e.preventDefault();
        e.currentTarget.focus();
        start.current = at(e);
        const move = (m: MouseEvent) => {
          onDrag(at(m) - start.current);
          start.current = at(m);
        };
        const up = () => {
          window.removeEventListener('mousemove', move);
          window.removeEventListener('mouseup', up);
        };
        window.addEventListener('mousemove', move);
        window.addEventListener('mouseup', up);
      }}
    />
  );
}

export default function Pane({ children, ratio, label }: PaneProps) {
  return (
    <Box
      sx={{
        // flex-grow below 1 on a lone item fills only that fraction of the
        // row, so a pane shown by itself must be given ratio 1 by its parent.
        flex: ratio,
        minWidth: 120,
        overflow: 'auto',
        display: 'flex',
        flexDirection: 'column',
      }}
      data-pane={label}
    >
      {children}
    </Box>
  );
}
