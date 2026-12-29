// Notices.tsx — the log entries on show above the status bar, each with its
// sentence and at most one button. One stays until it is closed, except that a
// delete leaves by itself and an update cannot be closed.

import { useEffect } from 'react';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import IconButton from '@mui/material/IconButton';
import Paper from '@mui/material/Paper';
import Typography from '@mui/material/Typography';
import CloseIcon from '@mui/icons-material/Close';
import { closeNotice, useNotices } from '../hooks/useSession';
import type { LogEntry } from '../lib/generated/api';
import { isAbout, isDelete, isUpdate } from '../lib/logView';
import { restart } from '../lib/quit.tauri';

/** How long a delete can be undone from its notice. */
const DELETE_SHOWS_MS = 10_000;

interface Actions {
  /** Shows an entry in the log. */
  onShow: (seq: number) => void;
  /** Brings back the file deleted last. */
  onUndo: () => void;
}

const COLOR = { info: 'text.primary', warn: 'warning.main', error: 'error.main' } as const;

function Notice({ entry, onShow, onUndo }: Actions & { entry: LogEntry }) {
  const { seq, kind, level, message } = entry;
  const deletes = isDelete(entry);
  const update = isUpdate(entry);
  useEffect(() => {
    if (!deletes) return;
    const t = setTimeout(() => closeNotice(seq), DELETE_SHOWS_MS);
    return () => clearTimeout(t);
  }, [deletes, seq]);
  const does = (label: string, run: () => void) => (
    <Button
      onClick={() => {
        closeNotice(seq);
        run();
      }}
    >
      {label}
    </Button>
  );
  return (
    <Paper
      elevation={8}
      sx={{
        display: 'flex',
        alignItems: 'center',
        gap: 1,
        pl: 1.5,
        pr: 0.5,
        py: 0.5,
        border: 1,
        borderColor: 'divider',
      }}
    >
      <Typography variant="body2" sx={{ flex: 1, color: COLOR[level], overflowWrap: 'anywhere' }}>
        {message}
      </Typography>
      {update ? <Button onClick={() => void restart()}>Restart</Button> : null}
      {deletes ? does('Undo', onUndo) : null}
      {kind.type === 'export' && kind.warnings.length > 0 ? does('Show', () => onShow(seq)) : null}
      {update ? null : (
        <IconButton size="small" aria-label="Close notice" onClick={() => closeNotice(seq)}>
          <CloseIcon fontSize="small" />
        </IconButton>
      )}
    </Paper>
  );
}

export default function Notices({ root, ...actions }: Actions & { root: string | null }) {
  const notices = useNotices().filter((e) => isAbout(e, root));
  // The region stays, or a screen reader would not announce the text.
  return (
    <Box
      role="status"
      sx={{
        position: 'fixed',
        right: 16,
        bottom: 40,
        width: 'min(440px, calc(100vw - 32px))',
        maxHeight: '50vh',
        overflowY: 'auto',
        display: 'flex',
        flexDirection: 'column',
        gap: 1,
        zIndex: 'snackbar',
      }}
    >
      {notices.map((e) => (
        <Notice key={e.seq} entry={e} {...actions} />
      ))}
    </Box>
  );
}
