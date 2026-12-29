// OutlineView.tsx — document outline, one visual section in the side column.
//
// No panel chrome of its own: a caption line and rows. Click → line reveal.
// The rows are drawn again when the outline changes, not with each key typed.
//
// Sections own the indent hierarchy; labels / floats / inputs ride along
// as marker rows with a kind glyph + muted meta. Markers never change a
// section's level, so the indent column stays a pure section tree.

import { memo } from 'react';
import Box from '@mui/material/Box';
import List from '@mui/material/List';
import ListItemButton from '@mui/material/ListItemButton';
import ListItemIcon from '@mui/material/ListItemIcon';
import Typography from '@mui/material/Typography';
import TagIcon from '@mui/icons-material/Tag';
import ImageIcon from '@mui/icons-material/Image';
import TableChartIcon from '@mui/icons-material/TableChart';
import InputIcon from '@mui/icons-material/Input';
import type { OutlineEntry, OutlineKind } from '../lib/generated/structure';

function KindGlyph({ kind }: { kind: OutlineKind }) {
  // Sections need no glyph (indent is their signal); markers get one small
  // muted icon so a scan reads kind before text.
  switch (kind) {
    case 'label':
      return <TagIcon fontSize="small" color="action" sx={{ fontSize: 14 }} />;
    case 'figure':
      return <ImageIcon fontSize="small" color="action" sx={{ fontSize: 14 }} />;
    case 'table':
      return <TableChartIcon fontSize="small" color="action" sx={{ fontSize: 14 }} />;
    case 'input':
      return <InputIcon fontSize="small" color="action" sx={{ fontSize: 14 }} />;
    default:
      return null;
  }
}

function RowMeta({ entry }: { entry: OutlineEntry }) {
  // One muted word per marker: label key / file path / input path. Sections
  // show nothing (their title is the whole row).
  const meta = entry.detail;
  if (!meta || meta === entry.title) return null;
  return (
    <Typography
      variant="caption"
      color="text.secondary"
      noWrap
      sx={{ ml: 1, flexShrink: 0, maxWidth: '40%' }}
    >
      {meta}
    </Typography>
  );
}

export default memo(function OutlineView({
  entries,
  onJump,
}: {
  entries: OutlineEntry[];
  onJump: (line: number) => void;
}) {
  return (
    <Box sx={{ mt: 1 }}>
      <Typography
        variant="caption"
        color="text.secondary"
        sx={{ display: 'block', px: 1, pb: 0.5 }}
      >
        Outline ({entries.length})
      </Typography>
      {entries.length === 0 ? (
        <Typography variant="caption" color="text.secondary" sx={{ px: 2 }}>
          No sections in this file.
        </Typography>
      ) : (
        <List dense disablePadding>
          {entries.map((e, i) => (
            <ListItemButton
              key={`${e.line}-${i}`}
              onClick={() => onJump(e.line)}
              title={`Go to line ${e.line}`}
              sx={{ pl: 1 + e.level * 1.5, py: 0.25 }}
            >
              {e.kind !== 'section' ? (
                <ListItemIcon sx={{ minWidth: 22 }}>
                  <KindGlyph kind={e.kind} />
                </ListItemIcon>
              ) : null}
              <Typography variant="body2" noWrap sx={{ flex: 1, minWidth: 0 }}>
                {e.title}
              </Typography>
              <RowMeta entry={e} />
            </ListItemButton>
          ))}
        </List>
      )}
    </Box>
  );
});
