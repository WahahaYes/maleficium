// SettingsDialog.tsx — appearance controls over the prefs object, plus
// compile behavior.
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
import { THEME_CATALOG } from '../lib/themeCatalog';

function SwitchRow({
  label,
  checked,
  onChange,
}: {
  label: string;
  checked: boolean;
  onChange: (on: boolean) => void;
}) {
  return (
    <FormControlLabel
      sx={{ display: 'flex', ml: 0, mr: 0, justifyContent: 'space-between' }}
      labelPlacement="start"
      control={
        <Switch size="small" checked={checked} onChange={(e) => onChange(e.target.checked)} />
      }
      label={<Typography variant="body2">{label}</Typography>}
    />
  );
}

export default function SettingsDialog({
  open,
  onClose,
  prefs,
  onChange,
  precheckPopup,
  onPrecheckPopup,
}: {
  open: boolean;
  onClose: () => void;
  prefs: AppearancePrefs;
  onChange: (p: AppearancePrefs) => void;
  /** Whether pre-compile warnings open their panel after a compile. */
  precheckPopup: boolean;
  onPrecheckPopup: (on: boolean) => void;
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
          {THEME_CATALOG.map(({ id, name }) => (
            <MenuItem key={id} value={id}>
              {name}
            </MenuItem>
          ))}
        </TextField>
        <SwitchRow
          label="Dim PDF pages in a dark theme"
          checked={prefs.dimPages}
          onChange={(on) => set({ dimPages: on })}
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
        <Box sx={{ mt: 2 }}>
          <Typography variant="caption">Compile</Typography>
          <SwitchRow
            label="Show pre-compile warnings popup"
            checked={precheckPopup}
            onChange={onPrecheckPopup}
          />
        </Box>
      </DialogContent>
    </Dialog>
  );
}
