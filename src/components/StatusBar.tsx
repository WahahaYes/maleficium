// StatusBar.tsx — fixed 32px bottom bar: what goes on now (the compile and its
// number of problems, an export), the main file and the restorables. Each
// indicator is an icon whose tooltip and aria-label carry its explanation.

import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import ButtonBase from '@mui/material/ButtonBase';
import LinearProgress from '@mui/material/LinearProgress';
import Tooltip from '@mui/material/Tooltip';
import Typography from '@mui/material/Typography';
import CircleIcon from '@mui/icons-material/Circle';
import RestoreFromTrashIcon from '@mui/icons-material/RestoreFromTrash';
import WarningAmberIcon from '@mui/icons-material/WarningAmber';
import { useEffect, useState } from 'react';
import type { JobInfo, JobStatus } from '../lib/generated/api';
import { useSessionLog } from '../hooks/useSession';
import { doingOf } from '../lib/compileStatus';
import { canCancel, statusText, type ExportRun } from '../lib/exportProgress';
import { finishOf, lastCompile } from '../lib/logView';

/** The colour of how a compile ended. */
const ENDED_COLOR: Record<JobStatus, string> = {
  success: 'success.main',
  failed: 'error.main',
  'timed-out': 'error.main',
  cancelled: 'text.secondary',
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
  deletedCount,
  compile,
  root,
  view,
  onShow,
  run,
  onCancelExport,
}: {
  mainFile: string | null;
  /** Deleted files that can be restored. */
  deletedCount: number;
  /** The compile of the document on view, while it waits or runs. */
  compile: JobInfo | undefined;
  /** The open project. */
  root: string | null;
  /** The document on view, whose last compile the number of problems is of. */
  view: string | null;
  /** Shows an entry in the log. */
  onShow: (seq: number) => void;
  /** The export that runs. */
  run: ExportRun | null;
  onCancelExport: () => void;
}) {
  const log = useSessionLog();
  const running = compile && doingOf(compile);
  const last = running || view === null ? undefined : lastCompile(log, root, view);
  const message = running?.doing ?? last?.message ?? '';
  const finish = last && finishOf(last);
  const problems = finish ? finish.problems.length + finish.more : 0;
  const problemsTitle = `Show ${problems} problem${problems === 1 ? '' : 's'} in the log`;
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
      <Box
        sx={{
          color: finish ? ENDED_COLOR[finish.status] : running ? 'warning.main' : 'text.secondary',
          typography: 'caption',
          display: 'inline-flex',
          flexShrink: 0,
        }}
      >
        <CircleIcon fontSize="inherit" aria-hidden />
      </Box>
      <Tooltip title={message}>
        <Typography
          variant="caption"
          noWrap
          sx={{ flex: '1 1 auto', minWidth: 0, overflow: 'hidden', textOverflow: 'ellipsis' }}
        >
          {running?.since ? (
            <>
              compiling
              <Elapsed key={running.since} since={running.since} />
              {' · '}
            </>
          ) : null}
          {message}
        </Typography>
      </Tooltip>
      {run ? (
        <Typography variant="caption" noWrap sx={{ flexShrink: 0 }}>
          {statusText(run)}
          <Button onClick={onCancelExport} disabled={!canCancel(run)} sx={{ py: 0 }}>
            Cancel
          </Button>
        </Typography>
      ) : null}
      {last && problems > 0 ? (
        <Tooltip title={problemsTitle}>
          <ButtonBase
            onClick={() => onShow(last.seq)}
            aria-label={problemsTitle}
            sx={{
              flexShrink: 0,
              gap: 0.5,
              px: 0.75,
              border: 1,
              borderRadius: 1,
              borderColor: 'divider',
              typography: 'caption',
              color: finish?.problems.some((p) => p.severity === 'error')
                ? 'error.main'
                : 'warning.main',
              '&:hover': { bgcolor: 'action.hover' },
            }}
          >
            <WarningAmberIcon fontSize="inherit" aria-hidden />
            {problems}
          </ButtonBase>
        </Tooltip>
      ) : null}
      {mainFile ? (
        <Tooltip title={mainFile}>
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
      {running ? <LinearProgress sx={{ width: 120, height: 2, flexShrink: 0 }} /> : null}
    </Box>
  );
}
