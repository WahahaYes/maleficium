// TexFilesDialog.tsx — asks to download the TeX files; Escape is Later.

import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogContentText from '@mui/material/DialogContentText';
import DialogTitle from '@mui/material/DialogTitle';
import type { TexInstall } from '../lib/generated/api';
import { amount } from '../lib/texFiles';

export default function TexFilesDialog({
  install,
  onDownload,
  onLater,
}: {
  install: TexInstall;
  onDownload: () => void;
  onLater: () => void;
}) {
  return (
    <Dialog open onClose={onLater} maxWidth="xs" fullWidth data-testid="tex-files-dialog">
      <DialogTitle>Download the TeX files?</DialogTitle>
      <DialogContent>
        <DialogContentText>
          Maleficium needs its TeX files to compile papers: about {amount(install.downloadBytes)} to
          download, {amount(install.installedBytes)} on disk. This happens once; after that,
          compiling works offline.
        </DialogContentText>
      </DialogContent>
      <DialogActions>
        <Button onClick={onLater}>Later</Button>
        <Button variant="contained" onClick={onDownload}>
          Download
        </Button>
      </DialogActions>
    </Dialog>
  );
}
