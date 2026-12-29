// Notices.tsx — the log entries on show, in rows above the log, each with its
// sentence and at most one button. One stays until it is closed, except that a
// delete leaves by itself and an update cannot be closed.

import { useEffect } from 'react';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import IconButton from '@mui/material/IconButton';
import Typography from '@mui/material/Typography';
import CloseIcon from '@mui/icons-material/Close';
import { closeNotice, useNotices } from '../hooks/useSession';
import type { LogEntry } from '../lib/generated/api';
import { isAbout, isUpdate, trashToken } from '../lib/logView';
import { restart } from '../lib/quit.tauri';

/** How long a delete can be undone from its notice. */
const DELETE_SHOWS_MS = 10_000;

interface Actions {
  /** Shows an entry in the log. */
  onShow: (seq: number) => void;
  /** Restores the deleted file that `token` names. */
  onUndo: (token: string) => void;
}

const COLOR = { info: 'text.primary', warn: 'warning.main', error: 'error.main' } as const;

function Notice({ entry, onShow, onUndo }: Actions & { entry: LogEntry }) {
  const { seq, kind, level, message } = entry;
  const token = trashToken(entry);
  const update = isUpdate(entry);
  useEffect(() => {
    if (token === undefined) return;
    const t = setTimeout(() => closeNotice(seq), DELETE_SHOWS_MS);
    return () => clearTimeout(t);
  }, [token, seq]);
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
    <Box
      sx={{
        display: 'flex',
        alignItems: 'center',
        gap: 1,
        px: 1,
        borderTop: 1,
        borderColor: 'divider',
      }}
    >
      <Typography variant="body2" sx={{ flex: 1, color: COLOR[level], overflowWrap: 'anywhere' }}>
        {message}
      </Typography>
      {update ? <Button onClick={() => void restart()}>Restart</Button> : null}
      {token === undefined ? null : does('Undo', () => onUndo(token))}
      {kind.type === 'export' && kind.warnings.length > 0 ? does('Show', () => onShow(seq)) : null}
      {update ? null : (
        <IconButton size="small" aria-label="Close notice" onClick={() => closeNotice(seq)}>
          <CloseIcon fontSize="small" />
        </IconButton>
      )}
    </Box>
  );
}

export default function Notices({ root, ...actions }: Actions & { root: string | null }) {
  const notices = useNotices().filter((e) => isAbout(e, root));
  // The region stays, or a screen reader would not announce the text.
  return (
    <Box
      role="status"
      aria-atomic="false"
      sx={{ flexShrink: 0, maxHeight: '30vh', overflowY: 'auto', bgcolor: 'background.paper' }}
    >
      {notices.map((e) => (
        <Notice key={e.seq} entry={e} {...actions} />
      ))}
    </Box>
  );
}
