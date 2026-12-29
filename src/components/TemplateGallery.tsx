// TemplateGallery.tsx — New Project from Template.
//
// A failure is said in the status bar; a new project opens through the
// caller's open path.

import { useEffect, useState } from 'react';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import ButtonBase from '@mui/material/ButtonBase';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { homeDirectory, pickDirectory } from '../lib/dialogs.tauri';
import { errorText } from '../lib/errorText';
import type { Template } from '../lib/generated/api';
import { joinPath } from '../lib/paths';
import { request } from '../lib/service.tauri';
import { workspace } from '../lib/workspace';
import { FormDialog } from './SimpleDialogs';

export default function TemplateGallery({
  open,
  onClose,
  openRoot,
}: {
  open: boolean;
  onClose: () => void;
  openRoot: (root: string) => Promise<void>;
}) {
  const [templates, setTemplates] = useState<Template[]>([]);
  const [picked, setPicked] = useState<Template | null>(null);
  const [folder, setFolder] = useState('');
  const [location, setLocation] = useState('');
  const [busy, setBusy] = useState(false);

  // Opening starts from a clean pick; the list loads below.
  const [shown, setShown] = useState(false);
  if (open !== shown) {
    setShown(open);
    if (open) {
      setBusy(false);
      setPicked(null);
      setFolder('');
    }
  }

  useEffect(() => {
    if (open) {
      homeDirectory().then(
        (h) => setLocation((l) => l || h),
        () => undefined,
      );
      request('templateList', {}).then(setTemplates, (e: unknown) =>
        workspace.setStatus('templates unavailable: ' + errorText(e)),
      );
    }
  }, [open]);

  const ready = picked && location && folder.trim();

  async function browse() {
    const dir = await pickDirectory({
      title: 'Create the project in…',
      defaultPath: location || undefined,
    });
    if (dir) setLocation(dir);
  }

  async function create() {
    if (!picked || !ready) return;
    setBusy(true);
    try {
      const { path } = await request('templateCreate', {
        template: picked.id,
        parent: location,
        name: folder.trim(),
      });
      onClose();
      await openRoot(path);
    } catch (e) {
      workspace.setStatus(`could not create from ${picked.name}: ` + errorText(e));
    } finally {
      setBusy(false);
    }
  }

  if (!open) return null;
  return (
    <FormDialog
      open
      onClose={onClose}
      maxWidth="md"
      fullWidth
      aria-label="New project from template"
      onSubmit={() => void create()}
    >
      <DialogTitle>New Project from Template</DialogTitle>
      <DialogContent dividers>
        <Box
          sx={{
            display: 'grid',
            gridTemplateColumns: 'repeat(auto-fill, minmax(200px, 1fr))',
            gap: 1,
          }}
        >
          {templates.map((t) => (
            <ButtonBase
              key={t.id}
              data-template={t.id}
              onClick={() => {
                setPicked(t);
                setFolder(t.id);
              }}
              onDoubleClick={() => void create()}
              sx={{
                display: 'block',
                textAlign: 'left',
                p: 1.5,
                border: 1,
                borderRadius: 1,
                borderColor: picked?.id === t.id ? 'primary.main' : 'divider',
                bgcolor: picked?.id === t.id ? 'action.selected' : 'transparent',
                '&:hover': { bgcolor: 'action.hover' },
              }}
            >
              <Typography variant="subtitle2">{t.name}</Typography>
              <Typography variant="caption" color="text.secondary">
                {t.description}
              </Typography>
            </ButtonBase>
          ))}
        </Box>
      </DialogContent>
      <DialogActions sx={{ gap: 1, flexWrap: 'wrap' }}>
        <Typography
          variant="caption"
          color="text.secondary"
          data-destination
          sx={{ flexBasis: '100%' }}
        >
          {ready ? 'Creates ' + joinPath(location, folder.trim()) : ' '}
        </Typography>
        <TextField
          size="small"
          label="Location"
          value={location}
          slotProps={{ input: { readOnly: true } }}
          sx={{ flex: '1 1 260px' }}
        />
        <Button onClick={() => void browse()}>Browse…</Button>
        <TextField
          size="small"
          label="Folder name"
          value={folder}
          onChange={(e) => setFolder(e.target.value)}
          disabled={!picked}
          sx={{ flex: '1 1 160px' }}
        />
        <Button onClick={onClose}>Cancel</Button>
        <Button type="submit" variant="contained" disabled={!ready || busy}>
          Create
        </Button>
      </DialogActions>
    </FormDialog>
  );
}
