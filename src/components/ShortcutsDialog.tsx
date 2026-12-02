// ShortcutsDialog.tsx — discoverable keymap (`?` toolbar button).
//
// Lists every command's chord by its menu path, then the fixed gestures;
// unmounted when closed.

import Dialog from '@mui/material/Dialog';
import DialogTitle from '@mui/material/DialogTitle';
import DialogContent from '@mui/material/DialogContent';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableRow from '@mui/material/TableRow';
import { shortcutRows } from '../lib/keymap';
import { typeScale } from '../lib/theme';

export default function ShortcutsDialog({ open, onClose }: { open: boolean; onClose: () => void }) {
  return (
    <Dialog open={open} onClose={onClose} maxWidth="xs" fullWidth>
      <DialogTitle>Keyboard shortcuts</DialogTitle>
      <DialogContent>
        <Table size="small">
          <TableBody>
            {shortcutRows().map((k) => (
              <TableRow key={k.label}>
                <TableCell>{k.label}</TableCell>
                <TableCell align="right" sx={{ fontFamily: typeScale.uiMonoFamily }}>
                  {k.keys}
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      </DialogContent>
    </Dialog>
  );
}
