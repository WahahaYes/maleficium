// StatusBar.tsx — fixed 32px bottom bar (phase + timer + pre-compile warnings
// + widgets awaiting approval + offline badge + main + restorables).
//
// Constant height; scalar props only. Each indicator is an icon whose tooltip
// and aria-label carry its explanation. The revision count opens the History
// dialog; the approval count opens View > Widgets.

import Box from '@mui/material/Box';
import ButtonBase from '@mui/material/ButtonBase';
import LinearProgress from '@mui/material/LinearProgress';
import Tooltip from '@mui/material/Tooltip';
import Typography from '@mui/material/Typography';
import CircleIcon from '@mui/icons-material/Circle';
import GppMaybeOutlinedIcon from '@mui/icons-material/GppMaybeOutlined';
import HistoryIcon from '@mui/icons-material/History';
import RestoreFromTrashIcon from '@mui/icons-material/RestoreFromTrash';
import WarningAmberIcon from '@mui/icons-material/WarningAmber';
import type { CompilePhase } from '../hooks/useCompileRunner';
import type { OfflineBadge } from '../lib/compile';
import { WIDGETS_PANEL_PATH } from '../lib/widgets.view';

/** Theme palette key a status colour is drawn from. */
type PaletteKey = 'success.main' | 'error.main' | 'warning.main' | 'text.secondary';

const PHASE_COLOR: Record<CompilePhase, PaletteKey> = {
  idle: 'text.secondary',
  compiling: 'warning.main',
  success: 'success.main',
  failure: 'error.main',
};

const TONE_COLOR: Record<OfflineBadge['tone'], PaletteKey> = {
  success: 'success.main',
  warning: 'warning.main',
  error: 'error.main',
  neutral: 'text.secondary',
};

/** A count that opens what it counts: pre-compile warnings, widgets awaiting approval. */
const COUNT_CHIP_SX = {
  flexShrink: 0,
  gap: 0.5,
  px: 0.75,
  border: 1,
  borderRadius: 1,
  borderColor: 'divider',
  typography: 'caption',
  color: 'warning.main',
  '&:hover': { bgcolor: 'action.hover' },
} as const;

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

export default function StatusBar({
  mainFile,
  mainFileTitle,
  historyCount,
  revisionCount,
  revisionTitle,
  onOpenHistory,
  phase,
  timer,
  message,
  messageTitle,
  offline,
  warnings,
  onOpenWarnings,
  approvals,
  approvalsText,
  onOpenApprovals,
}: {
  mainFile: string | null;
  mainFileTitle: string | null;
  /** Undoable file-op depth. */
  historyCount: number;
  /** Revisions kept for the active file. */
  revisionCount: number;
  revisionTitle: string;
  onOpenHistory: () => void;
  phase: CompilePhase;
  timer: number;
  message: string;
  /** Tooltip for the message; defaults to the message itself. */
  messageTitle?: string;
  /** The project's offline readiness; absent outside a project. */
  offline: OfflineBadge | null;
  /** Pre-compile findings of the latest run; the chip opens their panel. */
  warnings: number;
  onOpenWarnings: () => void;
  /** Widgets and runtimes waiting for approval; the chip opens View > Widgets. */
  approvals: number;
  /** One sentence naming what waits. */
  approvalsText: string | null;
  onOpenApprovals: () => void;
}) {
  const color = PHASE_COLOR[phase];
  const warningsTitle = `${warnings} pre-compile warning${warnings === 1 ? '' : 's'} — click to review`;
  const approvalsTitle = `${approvalsText ?? `${approvals} waiting for approval.`} Click to review in ${WIDGETS_PANEL_PATH}.`;
  const trashTitle = `${historyCount} deleted file${historyCount === 1 ? '' : 's'} restorable (Edit → Undo Delete)`;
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
        <LabeledIcon label={`Compile status: ${phase}`}>
          <CircleIcon fontSize="inherit" />
        </LabeledIcon>
      </Box>
      <Tooltip title={messageTitle ?? message}>
        <Typography
          variant="caption"
          noWrap
          sx={{ flex: '1 1 auto', minWidth: 0, overflow: 'hidden', textOverflow: 'ellipsis' }}
        >
          {phase}
          {phase === 'compiling' ? ` ${timer}s` : ''} · {message}
        </Typography>
      </Tooltip>
      {warnings > 0 ? (
        <Tooltip title={warningsTitle}>
          <ButtonBase
            onClick={onOpenWarnings}
            data-testid="precheck-chip"
            aria-label={warningsTitle}
            sx={COUNT_CHIP_SX}
          >
            <WarningAmberIcon fontSize="inherit" aria-hidden />
            {warnings}
          </ButtonBase>
        </Tooltip>
      ) : null}
      {approvals > 0 ? (
        <Tooltip title={approvalsTitle}>
          <ButtonBase
            onClick={onOpenApprovals}
            data-testid="approval-chip"
            aria-label={approvalsTitle}
            sx={COUNT_CHIP_SX}
          >
            <GppMaybeOutlinedIcon fontSize="inherit" aria-hidden />
            {approvals}
          </ButtonBase>
        </Tooltip>
      ) : null}
      {offline ? (
        <Tooltip title={offline.title}>
          <Typography
            variant="caption"
            noWrap
            data-testid="offline-badge"
            sx={{
              flexShrink: 0,
              maxWidth: '30%',
              overflow: 'hidden',
              textOverflow: 'ellipsis',
              px: 0.75,
              border: 1,
              borderRadius: 1,
              borderColor: 'divider',
              color: TONE_COLOR[offline.tone],
            }}
          >
            {offline.label}
          </Typography>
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
      {historyCount > 0 ? (
        <Typography
          variant="caption"
          noWrap
          sx={{ flexShrink: 0, display: 'inline-flex', alignItems: 'center', gap: 0.5 }}
        >
          <LabeledIcon label={trashTitle}>
            <RestoreFromTrashIcon fontSize="inherit" />
          </LabeledIcon>
          {historyCount}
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
      {phase === 'compiling' ? (
        <LinearProgress sx={{ width: 120, height: 2, flexShrink: 0 }} />
      ) : null}
    </Box>
  );
}
