// UpdateBanner.tsx — the bar under the menu bar once Maleficium was replaced by
// another version. Nothing compiles until a restart, so it cannot be dismissed.

import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Typography from '@mui/material/Typography';
import { useUpdated } from '../hooks/useSession';
import { restart } from '../lib/quit.tauri';

export default function UpdateBanner() {
  const updated = useUpdated();
  // The region stays, or a screen reader would not announce the text.
  return (
    <Box role="status" sx={{ flexShrink: 0 }}>
      {updated && (
        <Box
          data-testid="update-banner"
          sx={{
            display: 'flex',
            alignItems: 'center',
            gap: 1.5,
            px: 1.5,
            py: 0.5,
            bgcolor: 'background.paper',
            borderBottom: 1,
            borderColor: 'divider',
          }}
        >
          <Typography variant="body2">Maleficium was updated.</Typography>
          <Button variant="contained" onClick={() => void restart()}>
            Restart
          </Button>
        </Box>
      )}
    </Box>
  );
}
