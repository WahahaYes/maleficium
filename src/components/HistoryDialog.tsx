// HistoryDialog.tsx — per-file revision list with restore.
//
// Presentational only: rows and caps arrive already formatted.
// Restoring keeps a revision of what was on disk first, so it is undoable
// from this same list.

import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { HISTORY_EMPTY, HISTORY_UNAVAILABLE, type FileHistory } from '../lib/history.view';
import { relOf, type ProjectFile } from '../lib/projectFile';

export default function HistoryDialog({
  open,
  onClose,
  listed,
  restoringRev,
  onRestore,
}: {
  open: boolean;
  onClose: () => void;
  /** The file and its revisions; null when they cannot be listed. */
  listed: FileHistory | null;
  /** Revision currently being written back, if any. */
  restoringRev: string | null;
  onRestore: (file: ProjectFile, rev: string) => void;
}) {
  // Closing it would let the file be edited while it is written back.
  const restoring = restoringRev != null;
  return (
    <Dialog open={open} onClose={restoring ? undefined : onClose} maxWidth="sm" fullWidth>
      <DialogTitle sx={{ pb: 0.5 }}>
        History
        {listed ? (
          <Typography variant="caption" color="text.secondary" sx={{ display: 'block' }} noWrap>
            {relOf(listed.file)}
          </Typography>
        ) : null}
      </DialogTitle>
      <DialogContent>
        {!listed ? (
          <Typography variant="body2" color="text.secondary">
            {HISTORY_UNAVAILABLE}
          </Typography>
        ) : listed.rows.length === 0 ? (
          <Typography variant="body2" color="text.secondary">
            {HISTORY_EMPTY}
          </Typography>
        ) : (
          <>
            <Table size="small">
              <TableBody>
                {listed.rows.map((r) => (
                  <TableRow key={r.rev}>
                    <TableCell>
                      {r.when}
                      {r.latest ? (
                        <Typography variant="caption" color="text.secondary" sx={{ ml: 1 }}>
                          latest
                        </Typography>
                      ) : null}
                    </TableCell>
                    <TableCell align="right" sx={{ color: 'text.secondary' }}>
                      {r.size}
                    </TableCell>
                    <TableCell align="right" sx={{ width: 96 }}>
                      <Button
                        size="small"
                        disabled={restoring}
                        onClick={() => onRestore(listed.file, r.rev)}
                      >
                        {restoringRev === r.rev ? 'Restoring…' : 'Restore'}
                      </Button>
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
            {listed.notice ? (
              <Typography variant="caption" color="text.secondary" sx={{ display: 'block', mt: 1 }}>
                {listed.notice}
              </Typography>
            ) : null}
            <Typography
              variant="caption"
              color="text.secondary"
              sx={{ display: 'block', mt: listed.notice ? 0.5 : 1 }}
            >
              {listed.summary}
            </Typography>
          </>
        )}
      </DialogContent>
      <DialogActions>
        <Button variant="contained" disabled={restoring} onClick={onClose}>
          Close
        </Button>
      </DialogActions>
    </Dialog>
  );
}
