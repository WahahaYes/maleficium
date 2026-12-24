// TemplateGallery.tsx — New Project from Template.
//
// Every outcome is reported on the bus; a new project opens through the
// caller's open path with its main file associated.

import { useEffect, useState } from 'react';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import ButtonBase from '@mui/material/ButtonBase';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { errorText } from '../lib/errorText';
import { emit } from '../lib/events';
import { dialog } from '../lib/fs-provider';
import { homeDirectory } from '../lib/fs-provider.tauri';
import { joinPath } from '../lib/paths';
import {
  galleryGroups,
  instantiateTemplate,
  listTemplates,
  type TemplateInfo,
} from '../lib/templates';
import { FormDialog } from './SimpleDialogs';

export default function TemplateGallery({
  open,
  onClose,
  openRoot,
}: {
  open: boolean;
  onClose: () => void;
  /** Open `root`; `main` is recorded as its main file under the grant's root id. */
  openRoot: (root: string, main?: string) => Promise<void>;
}) {
  const [templates, setTemplates] = useState<TemplateInfo[]>([]);
  const [picked, setPicked] = useState<TemplateInfo | null>(null);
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
      listTemplates().then(
        (l) => setTemplates(l.templates),
        (e: unknown) =>
          emit({
            scope: 'app',
            kind: 'error',
            actor: 'system',
            message: 'templates unavailable: ' + errorText(e),
            event: { action: 'template.list-failed', error: errorText(e) },
          }),
      );
    }
  }, [open]);

  async function browse() {
    const dir = await dialog().openDirectory({
      title: 'Create the project in…',
      defaultPath: location || undefined,
    });
    if (dir) setLocation(dir);
  }

  async function create() {
    if (!picked || !location) return;
    setBusy(true);
    try {
      const c = await instantiateTemplate(picked.id, location, folder.trim() || picked.id);
      emit({
        scope: 'app',
        kind: 'success',
        actor: 'user',
        message: `new project from ${picked.name}: ${c.root}`,
        event: { action: 'template.create', template: picked.id, root: c.root },
      });
      onClose();
      await openRoot(c.root, c.main);
    } catch (e) {
      emit({
        scope: 'app',
        kind: 'error',
        actor: 'user',
        message: `could not create from ${picked.name}: ` + errorText(e),
        event: {
          action: 'template.create-failed',
          template: picked.id,
          error: errorText(e),
        },
      });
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
        {galleryGroups(templates).map((g) => (
          <Box key={g.category} sx={{ mb: 2 }}>
            <Typography variant="overline" color="text.secondary">
              {g.category}
            </Typography>
            <Box
              sx={{
                display: 'grid',
                gridTemplateColumns: 'repeat(auto-fill, minmax(200px, 1fr))',
                gap: 1,
              }}
            >
              {g.items.map((t) => (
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
          </Box>
        ))}
      </DialogContent>
      <DialogActions sx={{ gap: 1, flexWrap: 'wrap' }}>
        <Typography
          variant="caption"
          color="text.secondary"
          data-destination
          sx={{ flexBasis: '100%' }}
        >
          {picked && location ? 'Creates ' + joinPath(location, folder.trim() || picked.id) : ' '}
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
        <Button type="submit" variant="contained" disabled={!picked || !location || busy}>
          Create
        </Button>
      </DialogActions>
    </FormDialog>
  );
}
