// LogPanel.tsx — the session's log under the panes: what the user, an agent or
// the app did, newest last.
//
// The list follows the newest entry. While the user reads further up nothing
// moves under them: new entries come below, and the rows they started from stay
// as long as the window holds them.

import {
  memo,
  useCallback,
  useEffect,
  useImperativeHandle,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type Ref,
} from 'react';
import { flushSync } from 'react-dom';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import ButtonBase from '@mui/material/ButtonBase';
import Divider from '@mui/material/Divider';
import IconButton from '@mui/material/IconButton';
import Tooltip from '@mui/material/Tooltip';
import Typography from '@mui/material/Typography';
import ExpandLessIcon from '@mui/icons-material/ExpandLess';
import ExpandMoreIcon from '@mui/icons-material/ExpandMore';
import { useSessionLog } from '../hooks/useSession';
import type { LogEntry } from '../lib/generated/api';
import { request } from '../lib/service.tauri';
import { finishOf, isAbout, offersPackage } from '../lib/logView';
import { fileIn, type ProjectFile } from '../lib/projectFile';
import { typeScale } from '../lib/theme';
import { PaneSplitter } from './Pane';

/** How many entries are drawn, the newest. */
const DRAWN = 100;

interface Places {
  /** The open project. */
  root: string | null;
  onJump: (file: ProjectFile, line: number) => void;
  /** Adds the missing interactive package beside the compiled main file. */
  onAddPackage: (target: ProjectFile) => void;
}

export interface LogHandle {
  /** Scrolls to the entry `seq`. */
  show: (seq: number) => void;
}

/** How many of the last lines of the engine's output are shown. */
const LINES_SHOWN = 500;

/** What the engine printed for a compile, as far as the session still has it. */
function Transcript({ job }: { job: string }) {
  const [lines, setLines] = useState<readonly string[] | null>(null);
  useEffect(() => {
    let shown = true;
    const show = (lines: readonly string[]) => shown && setLines(lines);
    request('jobPoll', { job, waitMs: null, tail: LINES_SHOWN }).then(
      (polled) => show(polled.lines),
      () => show([]),
    );
    return () => {
      shown = false;
    };
  }, [job]);
  const top = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    // Its result is no cleanup: Chromium returns a promise.
    if (lines) top.current?.parentElement?.scrollIntoView();
  }, [lines]);
  return (
    <div ref={top}>
      {lines?.length === 0 ? (
        <div className="quiet">This compile's output is not here.</div>
      ) : (
        <pre>{lines?.join('\n')}</pre>
      )}
    </div>
  );
}

const Row = memo(function Row({
  entry,
  offers,
  onToggle,
  root,
  onJump,
  onAddPackage,
}: Places & {
  entry: LogEntry;
  /** Whether it offers to add the missing package. */
  offers: boolean;
  /** Its engine output was opened or closed. */
  onToggle: () => void;
}) {
  const [open, setOpen] = useState(false);
  const { kind } = entry;
  const text = (
    <span className={entry.level}>
      {new Date(entry.at).toLocaleTimeString()} {entry.actor === 'agent' ? '[agent] ' : ''}
      {entry.message}
    </span>
  );
  if (kind.type === 'compile' && kind.what.type === 'started')
    return <Divider textAlign="left">{text}</Divider>;
  if (kind.type === 'export')
    return (
      <div data-seq={entry.seq}>
        {text}
        {kind.warnings.map((w, i) => (
          <div key={i} className="problem warning">
            {w}
          </div>
        ))}
      </div>
    );
  const finish = finishOf(entry);
  if (kind.type !== 'compile' || !finish) return <div>{text}</div>;
  const { job, main } = kind;
  return (
    <div data-seq={entry.seq}>
      {text}
      {offers && root !== null && main !== undefined ? (
        <Button
          size="small"
          onClick={() => onAddPackage(fileIn(root, main))}
          data-testid="log-add-package"
          sx={{ ml: 1, py: 0 }}
        >
          Add it to the project
        </Button>
      ) : null}
      {finish.problems.map((p, i) => {
        const rel = entry.rootId === root ? p.path : undefined;
        const said = `${p.path ? `${p.path}:${p.line}: ` : ''}${p.message}`;
        return rel !== undefined && root !== null ? (
          <ButtonBase
            key={i}
            className={`problem ${p.severity}`}
            title={`Go to ${rel}:${p.line}`}
            onClick={() => onJump(fileIn(root, rel), p.line)}
          >
            {said}
          </ButtonBase>
        ) : (
          <div key={i} className={`problem ${p.severity}`}>
            {said}
          </div>
        );
      })}
      {finish.more > 0 ? <div className="problem quiet">and {finish.more} more</div> : null}
      {job !== undefined ? (
        <details
          onToggle={(e) => {
            setOpen(e.currentTarget.open);
            onToggle();
          }}
        >
          <summary>Engine output</summary>
          {open ? <Transcript job={job} /> : null}
        </details>
      ) : null}
    </div>
  );
});

function Entries({
  entries,
  offer,
  height,
  ref,
  ...places
}: Places & {
  entries: readonly LogEntry[];
  offer: number | null;
  height: number;
  ref: Ref<LogHandle>;
}) {
  const scroller = useRef<HTMLDivElement>(null);
  /** The first entry drawn while the user reads further up; null while the list follows. */
  const [from, setFrom] = useState<number | null>(null);
  const rows = useMemo(
    () => (from === null ? entries.slice(-DRAWN) : entries.filter((e) => e.seq >= from)),
    [entries, from],
  );
  /** The first entry drawn: a ref, so `look` stays the same and no row redraws. */
  const first = useRef<number | null>(null);
  useLayoutEffect(() => {
    first.current = rows.length > 0 ? rows[0].seq : null;
    const el = scroller.current;
    if (el && from === null) el.scrollTop = el.scrollHeight;
  }, [rows, from, height]);
  useImperativeHandle(ref, () => ({
    show: (seq) => {
      flushSync(() => setFrom(Math.min(first.current ?? seq, seq)));
      scroller.current?.querySelector(`[data-seq="${seq}"]`)?.scrollIntoView();
    },
  }));
  const look = useCallback(() => {
    const el = scroller.current;
    if (el) setFrom(el.scrollHeight - el.scrollTop - el.clientHeight > 4 ? first.current : null);
  }, []);
  return (
    <Box
      ref={scroller}
      role="log"
      aria-label="Log entries"
      aria-live="off"
      tabIndex={0}
      onScroll={look}
      sx={{
        flex: 1,
        minHeight: 0,
        overflow: 'auto',
        px: 2,
        fontFamily: typeScale.uiMonoFamily,
        fontSize: typeScale.dense,
        lineHeight: 1.6,
        overflowWrap: 'anywhere',
        '& .warn, & .warning': { color: 'warning.main' },
        '& .error': { color: 'error.main' },
        '& .quiet, & summary, & .MuiDivider-root': { color: 'text.secondary' },
        '& .MuiDivider-root': { font: 'inherit' },
        '& .problem, & details': { display: 'block', pl: 2 },
        '& .problem': { width: '100%', textAlign: 'left', font: 'inherit' },
        '& button.problem:hover, & button.problem:focus-visible': { bgcolor: 'action.hover' },
        '& summary': { cursor: 'pointer' },
        '& pre': { m: 0, font: 'inherit', whiteSpace: 'pre-wrap' },
      }}
    >
      {rows.length === 0 ? <div className="quiet">Nothing to show.</div> : null}
      {rows.map((e) => (
        <Row key={e.seq} entry={e} offers={e.seq === offer} onToggle={look} {...places} />
      ))}
    </Box>
  );
}

export default memo(function LogPanel({
  height,
  onDrag,
  onKeyResize,
  collapsed,
  onToggleCollapse,
  ref,
  ...places
}: Places & {
  ref: Ref<LogHandle>;
  height: number;
  onDrag: (dy: number) => void;
  onKeyResize: (dir: 1 | -1) => void;
  collapsed: boolean;
  onToggleCollapse: () => void;
}) {
  const { root } = places;
  const log = useSessionLog();
  /** The open project's entries, and those about none. */
  const entries = useMemo(() => log.filter((e) => isAbout(e, root)), [log, root]);
  const offer = useMemo(() => offersPackage(log, root), [log, root]);
  const label = collapsed ? 'Expand log' : 'Collapse log';
  return (
    <Box
      sx={{
        flexShrink: 0,
        display: 'flex',
        flexDirection: 'column',
        height: collapsed ? 32 : height,
        maxHeight: '60vh',
        borderTop: collapsed ? 1 : 0,
        borderColor: 'divider',
      }}
    >
      {collapsed ? null : (
        <PaneSplitter horizontal label="Resize log" onDrag={onDrag} onKeyResize={onKeyResize} />
      )}
      <Box
        sx={{
          display: 'flex',
          alignItems: 'center',
          gap: 1,
          px: 1,
          pb: 0.5,
          flexShrink: 0,
        }}
      >
        <Typography variant="caption">
          Log ({entries.length > DRAWN ? `last ${DRAWN} of ` : ''}
          {entries.length})
        </Typography>
        <Box sx={{ flex: 1 }} />
        <Tooltip title={label}>
          <IconButton size="small" aria-label={label} onClick={onToggleCollapse}>
            {collapsed ? <ExpandLessIcon fontSize="small" /> : <ExpandMoreIcon fontSize="small" />}
          </IconButton>
        </Tooltip>
      </Box>
      {collapsed ? null : (
        <Entries key={root} entries={entries} offer={offer} height={height} ref={ref} {...places} />
      )}
    </Box>
  );
});
