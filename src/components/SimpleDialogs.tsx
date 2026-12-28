import { useState, type SyntheticEvent } from 'react';
import { flushSync } from 'react-dom';
import Button from '@mui/material/Button';
import Dialog, { type DialogProps } from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';

/** A dialog that is one form: Enter in any of its fields does what its submit button does. */
export function FormDialog({
  onSubmit,
  ...props
}: Omit<DialogProps, 'onSubmit' | 'slotProps'> & { onSubmit: () => void }) {
  return (
    <Dialog
      {...props}
      slotProps={{
        paper: {
          component: 'form',
          onSubmit: (e: SyntheticEvent) => {
            e.preventDefault();
            onSubmit();
          },
        },
      }}
    />
  );
}

/** A dialog that asks for one line of text. */
export function FieldDialog({
  open,
  title,
  label,
  placeholder,
  initial,
  action,
  onClose,
  onSubmit,
}: {
  open: boolean;
  title: string;
  /** The field's accessible name. */
  label: string;
  placeholder?: string;
  /** The text the field holds, selected, each time the dialog opens. */
  initial: () => string;
  /** The submit button's text. */
  action: string;
  onClose: () => void;
  /** Gets the trimmed text, which is never empty, once the dialog has closed. */
  onSubmit: (text: string) => void;
}) {
  const [draft, setDraft] = useState('');
  const [wasOpen, setWasOpen] = useState(false);
  if (open !== wasOpen) {
    setWasOpen(open);
    if (open) setDraft(initial());
  }
  const text = draft.trim();
  return (
    <FormDialog
      open={open}
      onClose={onClose}
      maxWidth="xs"
      fullWidth
      onSubmit={() => {
        // An open dialog takes back any focus that `onSubmit` gives away.
        flushSync(onClose);
        onSubmit(text);
      }}
    >
      <DialogTitle>{title}</DialogTitle>
      <DialogContent>
        <TextField
          autoFocus
          fullWidth
          size="small"
          placeholder={placeholder}
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          onFocus={(e) => e.target.select()}
          slotProps={{ htmlInput: { 'aria-label': label } }}
        />
      </DialogContent>
      <DialogActions>
        <Button onClick={onClose}>Cancel</Button>
        <Button type="submit" variant="contained" disabled={!text}>
          {action}
        </Button>
      </DialogActions>
    </FormDialog>
  );
}

export function AboutDialog({ open, onClose }: { open: boolean; onClose: () => void }) {
  return (
    <Dialog open={open} onClose={onClose} maxWidth="xs">
      <DialogTitle>About Maleficium</DialogTitle>
      <DialogContent>
        <Typography variant="body2">
          Maleficium — desktop-native LaTeX editor (Tauri 2 + React + Tectonic sidecar).
        </Typography>
        <Typography variant="caption" color="text.secondary" sx={{ display: 'block', mt: 1 }}>
          Version {__APP_VERSION__} · offline-first.
        </Typography>
        <Typography variant="caption" color="text.secondary" sx={{ display: 'block', mt: 1 }}>
          SyncTeX navigation by Jérôme Laurens (MIT) — bundled sidecar.
        </Typography>
      </DialogContent>
      <DialogActions>
        <Button variant="contained" onClick={onClose}>
          Close
        </Button>
      </DialogActions>
    </Dialog>
  );
}
