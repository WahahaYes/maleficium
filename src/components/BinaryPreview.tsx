// BinaryPreview.tsx — rich preview for non-text files.
//
// Images render, PDFs reuse the continuous Preview, anything else gets a
// notice that names its type.

import { useEffect, useState } from 'react';
import Box from '@mui/material/Box';
import Typography from '@mui/material/Typography';
import { extOf, kindOf } from '../lib/fileKind';
import { partsOf, relOf, type ProjectFile } from '../lib/projectFile';
import { blob } from '../lib/service.tauri';
import { errorText } from '../lib/errorText';
import Preview from './Preview';

/** A picture of the project, shown from an object URL that goes with it. */
function ImagePreview({ path }: { path: ProjectFile }) {
  const [url, setUrl] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    let obj: string | null = null;
    blob('fileReadBytes', partsOf(path)).then(
      (bytes) => {
        if (!live) return;
        const ext = extOf(path).slice(1);
        const type = `image/${{ jpg: 'jpeg', svg: 'svg+xml' }[ext] ?? ext}`;
        obj = URL.createObjectURL(new Blob([new Uint8Array(bytes)], { type }));
        setUrl(obj);
      },
      (e: unknown) => {
        if (live) setError(`Preview unavailable: ${errorText(e, 120)}`);
      },
    );
    return () => {
      live = false;
      if (obj) URL.revokeObjectURL(obj);
    };
  }, [path]);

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

export default function BinaryPreview({ path }: { path: ProjectFile }) {
  const kind = kindOf(path);
  if (kind === 'image') return <ImagePreview path={path} />;
  // Source PDFs render through the same scroller as compiled output.
  if (kind === 'pdf') return <Preview key={path} file={path} pdfPath={null} />;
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
