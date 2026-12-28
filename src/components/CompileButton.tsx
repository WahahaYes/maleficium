// CompileButton.tsx — the compile/cancel icon button.
//
// Play starts a compile; while one runs the same button shows Stop and
// cancels it. The tooltip names the file.

import IconButton from '@mui/material/IconButton';
import Tooltip from '@mui/material/Tooltip';
import PlayArrowIcon from '@mui/icons-material/PlayArrow';
import StopIcon from '@mui/icons-material/Stop';

export default function CompileButton({
  mainRel,
  compiling,
  onCompile,
  onCancel,
}: {
  /** The file Compile builds; null with none. */
  mainRel: string | null;
  /** The document on view while its compile runs. */
  compiling: string | null;
  onCompile: () => void;
  onCancel: () => void;
}) {
  const label =
    compiling !== null ? `Cancel ${compiling}` : `Compile ${mainRel ?? 'the main file'}`;
  return (
    <Tooltip title={label} placement="bottom">
      <IconButton
        size="small"
        color={compiling !== null ? 'error' : 'primary'}
        aria-label={label}
        onClick={() => (compiling !== null ? onCancel() : onCompile())}
      >
        {compiling !== null ? <StopIcon fontSize="small" /> : <PlayArrowIcon fontSize="small" />}
      </IconButton>
    </Tooltip>
  );
}
