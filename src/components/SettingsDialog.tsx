// SettingsDialog.tsx — appearance controls over the prefs object.
//
// Every control writes through its callback; persistence lives with the caller.

import Dialog from '@mui/material/Dialog';
import DialogTitle from '@mui/material/DialogTitle';
import DialogContent from '@mui/material/DialogContent';
import FormControlLabel from '@mui/material/FormControlLabel';
import MenuItem from '@mui/material/MenuItem';
import Slider from '@mui/material/Slider';
import Switch from '@mui/material/Switch';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import Box from '@mui/material/Box';
import type { AppearancePrefs } from '../lib/appearance';
import { THEMES } from '../lib/theme';

export default function SettingsDialog({
  open,
  onClose,
  prefs,
  onChange,
}: {
  open: boolean;
  onClose: () => void;
  prefs: AppearancePrefs;
  onChange: (p: AppearancePrefs) => void;
}) {
  const set = (patch: Partial<AppearancePrefs>) => onChange({ ...prefs, ...patch });
  return (
    <Dialog open={open} onClose={onClose} maxWidth="xs" fullWidth>
      <DialogTitle>Settings</DialogTitle>
      <DialogContent>
        <TextField
          select
          fullWidth
          size="small"
          label="Theme"
          value={prefs.accent}
          onChange={(e) => set({ accent: e.target.value })}
          sx={{ my: 2 }}
        >
          <MenuItem value="default">Default</MenuItem>
          {THEMES.map(({ id, name }) => (
            <MenuItem key={id} value={id}>
              {name}
            </MenuItem>
          ))}
        </TextField>
        <FormControlLabel
          sx={{ display: 'flex', ml: 0, mr: 0, justifyContent: 'space-between' }}
          labelPlacement="start"
          control={
            <Switch
              size="small"
              checked={prefs.dimPages}
              onChange={(e) => set({ dimPages: e.target.checked })}
            />
          }
          label={<Typography variant="body2">Dim PDF pages in a dark theme</Typography>}
        />
        <Box sx={{ mt: 2 }}>
          <Typography variant="caption">Editor size · {prefs.editorSize}px</Typography>
          <Slider
            size="small"
            value={prefs.editorSize}
            min={11}
            max={18}
            marks={[
              { value: 12, label: 'S' },
              { value: 14, label: 'M' },
              { value: 16, label: 'L' },
            ]}
            onChange={(_, v) => set({ editorSize: v })}
            aria-label="Editor size"
            sx={{ mt: 1, mb: 3 }}
          />
        </Box>
      </DialogContent>
    </Dialog>
  );
}
