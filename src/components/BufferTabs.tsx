// BufferTabs.tsx — visible open-file tabs.
//
// One chip per open buffer; labels are basenames; close evicts from the map.

import Box from '@mui/material/Box';
import Chip from '@mui/material/Chip';
import { baseName } from '../lib/paths';
import { relOf, type ProjectFile } from '../lib/projectFile';

export default function BufferTabs({
  buffers,
  active,
  onSelect,
  onClose,
}: {
  buffers: Map<ProjectFile, { dirty: boolean }>;
  active: ProjectFile;
  onSelect: (path: ProjectFile) => void;
  onClose: (path: ProjectFile) => void;
}) {
  if (buffers.size === 0) return null;
  // Stable order: insertion order of the Map (open order).
  return (
    <Box
      role="tablist"
      aria-label="Open files"
      sx={{ display: 'flex', gap: 0.5, overflowX: 'auto', py: 0.5, flexShrink: 0 }}
      onKeyDown={(e) => {
        if (e.key !== 'Tab' || !e.ctrlKey) return;
        e.preventDefault();
        const keys = [...buffers.keys()];
        const i = keys.indexOf(active);
        const n = e.shiftKey ? (i - 1 + keys.length) % keys.length : (i + 1) % keys.length;
        onSelect(keys[n]);
      }}
    >
      {[...buffers.keys()].map((p) => {
        const dirty = buffers.get(p)?.dirty;
        return (
          <Chip
            key={p}
            role="tab"
            aria-selected={p === active}
            label={`${baseName(p)}${dirty ? ' ●' : ''}`}
            title={relOf(p)}
            size="small"
            color={p === active ? 'primary' : 'default'}
            variant={p === active ? 'filled' : 'outlined'}
            onClick={() => onSelect(p)}
            onDelete={() => onClose(p)}
            sx={{ maxWidth: 180 }}
          />
        );
      })}
    </Box>
  );
}
