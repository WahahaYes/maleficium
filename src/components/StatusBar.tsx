// StatusBar.tsx — fixed 32px bottom bar (phase + timer + pre-compile warnings
// + main + restorables).
//
// Constant height; scalar props only. Each indicator is an icon whose tooltip
// and aria-label carry its explanation. The revision count opens the History
// dialog.

import Box from '@mui/material/Box';
import ButtonBase from '@mui/material/ButtonBase';
import LinearProgress from '@mui/material/LinearProgress';
import Tooltip from '@mui/material/Tooltip';
import Typography from '@mui/material/Typography';
import CircleIcon from '@mui/icons-material/Circle';
import HistoryIcon from '@mui/icons-material/History';
import RestoreFromTrashIcon from '@mui/icons-material/RestoreFromTrash';
import WarningAmberIcon from '@mui/icons-material/WarningAmber';
import { useEffect, useState } from 'react';
import type { StatusLine } from '../lib/compileStatus';

/** Theme palette key a status colour is drawn from. */
type PaletteKey = 'success.main' | 'error.main' | 'warning.main' | 'text.secondary';

const PHASE_COLOR: Record<StatusLine['phase'], PaletteKey> = {
  idle: 'text.secondary',
  installing: 'warning.main',
  compiling: 'warning.main',
  success: 'success.main',
  failure: 'error.main',
};

/** An icon that names itself to assistive tech and on hover. */
function LabeledIcon({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <Tooltip title={label}>
      <Box component="span" role="img" aria-label={label} sx={{ display: 'inline-flex' }}>
        {children}
      </Box>
    </Tooltip>
  );
}

/** The seconds since `since`. */
function Elapsed({ since }: { since: number }) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), 500);
    return () => clearInterval(t);
  }, []);
  return <> {Math.max(0, Math.floor((now - since) / 1000))}s</>;
}

export default function StatusBar({
  mainFile,
  mainFileTitle,
  deletedCount,
  revisionCount,
  revisionTitle,
  onOpenHistory,
  status,
  warnings,
  onOpenWarnings,
}: {
  mainFile: string | null;
  mainFileTitle: string | null;
  /** Deleted files that can be restored. */
  deletedCount: number;
  /** Revisions kept for the active file. */
  revisionCount: number;
  revisionTitle: string;
  onOpenHistory: () => void;
  status: StatusLine;
  /** Pre-compile findings of the document on view; the chip opens their panel. */
  warnings: number;
  onOpenWarnings: () => void;
}) {
  const { phase, since, message, title } = status;
  const color = PHASE_COLOR[phase];
  const warningsTitle = `${warnings} pre-compile warning${warnings === 1 ? '' : 's'} — click to review`;
  const trashTitle = `${deletedCount} deleted file${deletedCount === 1 ? '' : 's'} restorable (Edit → Undo Delete)`;
  return (
    <Box
      sx={{
        height: 32,
        flexShrink: 0,
        display: 'flex',
        alignItems: 'center',
        gap: 1,
        px: 1,
        borderTop: 1,
        borderColor: 'divider',
        overflow: 'hidden',
      }}
    >
      <Box sx={{ color, typography: 'caption', display: 'inline-flex', flexShrink: 0 }}>
        {phase === 'idle' ? (
          <CircleIcon fontSize="inherit" aria-hidden />
        ) : (
          <LabeledIcon label={`Compile status: ${phase}`}>
            <CircleIcon fontSize="inherit" />
          </LabeledIcon>
        )}
      </Box>
      <Tooltip title={title ?? message}>
        <Typography
          variant="caption"
          noWrap
          sx={{ flex: '1 1 auto', minWidth: 0, overflow: 'hidden', textOverflow: 'ellipsis' }}
        >
          {phase === 'idle' ? null : phase}
          {since === null ? null : <Elapsed key={since} since={since} />}
          {phase === 'idle' ? null : ' · '}
          {message}
        </Typography>
      </Tooltip>
      {warnings > 0 ? (
        <Tooltip title={warningsTitle}>
          <ButtonBase
            onClick={onOpenWarnings}
            data-testid="precheck-chip"
            aria-label={warningsTitle}
            sx={{
              flexShrink: 0,
              gap: 0.5,
              px: 0.75,
              border: 1,
              borderRadius: 1,
              borderColor: 'divider',
              typography: 'caption',
              color: 'warning.main',
              '&:hover': { bgcolor: 'action.hover' },
            }}
          >
            <WarningAmberIcon fontSize="inherit" aria-hidden />
            {warnings}
          </ButtonBase>
        </Tooltip>
      ) : null}
      {mainFile ? (
        <Tooltip title={mainFileTitle ?? mainFile}>
          <Typography
            variant="caption"
            noWrap
            sx={{ flexShrink: 0, maxWidth: '30%', overflow: 'hidden', textOverflow: 'ellipsis' }}
          >
            {mainFile}
          </Typography>
        </Tooltip>
      ) : null}
      {deletedCount > 0 ? (
        <Typography
          variant="caption"
          noWrap
          sx={{ flexShrink: 0, display: 'inline-flex', alignItems: 'center', gap: 0.5 }}
        >
          <LabeledIcon label={trashTitle}>
            <RestoreFromTrashIcon fontSize="inherit" />
          </LabeledIcon>
          {deletedCount}
        </Typography>
      ) : null}
      {revisionCount > 0 ? (
        <Tooltip title={revisionTitle}>
          <ButtonBase
            onClick={onOpenHistory}
            aria-label={revisionTitle}
            sx={{
              flexShrink: 0,
              gap: 0.5,
              px: 0.5,
              borderRadius: 0.5,
              typography: 'caption',
              color: 'text.secondary',
              '&:hover': { color: 'text.primary', bgcolor: 'action.hover' },
            }}
          >
            <HistoryIcon fontSize="inherit" aria-hidden />
            {revisionCount}
          </ButtonBase>
        </Tooltip>
      ) : null}
      {phase === 'compiling' || phase === 'installing' ? (
        <LinearProgress sx={{ width: 120, height: 2, flexShrink: 0 }} />
      ) : null}
    </Box>
  );
}
