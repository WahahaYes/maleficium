// BinaryPreview.tsx — rich preview for non-text files.
//
// Images render, video plays (native controls), PDFs reuse the continuous
// Preview, anything unknown gets an honest binary notice (size + kind).
// Object URLs are revoked on path change/unmount.

import { useEffect, useState } from 'react';
import Box from '@mui/material/Box';
import Typography from '@mui/material/Typography';
import { loadPreviewBytes, previewKindFor, extOf, mimeFor } from '../lib/files';
import { relOf, type ProjectFile } from '../lib/projectFile';
import { errorText } from '../lib/errorText';
import Preview from './Preview';

export default function BinaryPreview({ path }: { path: ProjectFile }) {
  const kind = previewKindFor(path);
  const [url, setUrl] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (kind === 'pdf') return;
    let live = true;
    let obj: string | null = null;
    void (async () => {
      try {
        const bytes = await loadPreviewBytes(path);
        if (!live) return;
        const blob = new Blob([new Uint8Array(bytes)], { type: mimeFor(path) });
        obj = URL.createObjectURL(blob);
        if (live) setUrl(obj);
        else URL.revokeObjectURL(obj);
      } catch (e) {
        if (live) setError(`Preview unavailable: ${errorText(e, 120)}`);
      }
    })();
    return () => {
      live = false;
      if (obj) URL.revokeObjectURL(obj);
    };
  }, [path, kind]);

  if (kind === 'pdf') {
    // Source PDFs render through the same scroller as compiled output.
    return <Preview source={path} stamp={null} />;
  }

  if (error)
    return (
      <Typography variant="body2" color="error">
        {error}
      </Typography>
    );
  if (!url)
    return (
      <Typography variant="body2" color="text.secondary">
        Loading preview…
      </Typography>
    );

  if (kind === 'image') {
    return (
      <Box
        sx={{
          flex: 1,
          overflow: 'auto',
          display: 'flex',
          alignItems: 'flex-start',
          justifyContent: 'center',
          p: 1,
        }}
      >
        <Box component="img" src={url} alt={relOf(path)} sx={{ maxWidth: '100%' }} />
      </Box>
    );
  }

  if (kind === 'video') {
    return (
      <Box
        sx={{
          flex: 1,
          overflow: 'auto',
          display: 'flex',
          alignItems: 'flex-start',
          justifyContent: 'center',
          p: 1,
        }}
      >
        <Box component="video" src={url} controls sx={{ maxWidth: '100%' }} />
      </Box>
    );
  }

  // Fallback: unknown binary. Honest, never raw bytes in the editor.
  return (
    <Box sx={{ p: 2 }}>
      <Typography variant="body2">
        Binary file — no preview for this type ({extOf(path) || 'unknown'}).
      </Typography>
      <Typography variant="caption" color="text.secondary" sx={{ display: 'block', mt: 1 }}>
        Open externally to view. Path: {relOf(path)}
      </Typography>
    </Box>
  );
}
