// LogPanel.tsx — the session's log under the panes: what the user, an agent or
// the app did, newest last.
//
// The list follows the newest entry. While the user reads further up it shows
// the entries it had, so nothing moves under them.

import { memo, useCallback, useLayoutEffect, useMemo, useRef, useState } from 'react';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import ButtonBase from '@mui/material/ButtonBase';
import Divider from '@mui/material/Divider';
import IconButton from '@mui/material/IconButton';
import ToggleButton from '@mui/material/ToggleButton';
import ToggleButtonGroup from '@mui/material/ToggleButtonGroup';
import Tooltip from '@mui/material/Tooltip';
import Typography from '@mui/material/Typography';
import ExpandLessIcon from '@mui/icons-material/ExpandLess';
import ExpandMoreIcon from '@mui/icons-material/ExpandMore';
import { useSession, useSessionLog } from '../hooks/useSession';
import type { LogEntry } from '../lib/generated/api';
import { drawn, filterLog, finishOf, offersPackage, placeOf, type LogFilter } from '../lib/logView';
import { joinPath } from '../lib/paths';
import { LINES_KEPT } from '../lib/session';
import { typeScale } from '../lib/theme';

const KINDS: { id: LogFilter['kind']; label: string }[] = [
  { id: 'all', label: 'All' },
  { id: 'compile', label: 'Compile' },
  { id: 'file', label: 'Files' },
  { id: 'export', label: 'Export' },
];
const TOGGLES = [
  { id: 'agentOnly', label: 'Agent only' },
  { id: 'troubleOnly', label: 'Errors and warnings' },
  { id: 'allProjects', label: 'All projects' },
] as const;
const MIN_HEIGHT = 80;
const NUDGE = 20;

interface Places {
  /** The open project, and its folder. */
  root: string | null;
  rootPath: string | null;
  onJump: (rootPath: string, rel: string, line: number) => void;
  /** Adds the missing interactive package beside the compiled main file. */
  onAddPackage: (target: string) => void;
}

/** What the engine printed for a compile, as far as the window still has it. */
function Transcript({ job, root }: { job: string; root: string }) {
  const lines = useSession((s) => {
    const kept = s.get(root)?.transcript;
    return kept?.job === job ? kept.lines : null;
  });
  const top = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => top.current?.scrollIntoView(), []);
  return (
    <div ref={top}>
      {!lines ? (
        <div className="quiet">Only the latest compile's output is kept.</div>
      ) : lines.length === LINES_KEPT ? (
        <div className="quiet">The last {LINES_KEPT} lines:</div>
      ) : null}
      <pre>{lines?.join('\n')}</pre>
    </div>
  );
}

const Row = memo(function Row({
  entry,
  offers,
  onRead,
  root,
  rootPath,
  onJump,
  onAddPackage,
}: Places & {
  entry: LogEntry;
  /** Whether it offers to add the missing package. */
  offers: boolean;
  /** Its transcript was opened. */
  onRead: () => void;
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
  const finish = finishOf(entry);
  if (kind.type !== 'compile' || !finish) return <div>{text}</div>;
  const { job, main } = kind;
  return (
    <div>
      {text}
      {offers && rootPath !== null && main !== undefined ? (
        <Button
          size="small"
          onClick={() => onAddPackage(joinPath(rootPath, main))}
          data-testid="log-add-package"
          sx={{ ml: 1, py: 0 }}
        >
          Add it to the project
        </Button>
      ) : null}
      {finish.problems.map((p, i) => {
        const rel = placeOf(entry, p, root);
        const said = `${p.path ? `${p.path}:${p.line}: ` : ''}${p.message}`;
        return rel !== null && rootPath !== null ? (
          <ButtonBase
            key={i}
            className={`problem ${p.severity}`}
            title={`Go to ${rel}:${p.line}`}
            onClick={() => onJump(rootPath, rel, p.line)}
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
      {job !== undefined && entry.root !== undefined ? (
        <details
          onToggle={(e) => {
            setOpen(e.currentTarget.open);
            if (e.currentTarget.open) onRead();
          }}
        >
          <summary>Engine output</summary>
          {open ? <Transcript job={job} root={entry.root} /> : null}
        </details>
      ) : null}
    </div>
  );
});

function Entries({
  entries,
  offer,
  height,
  ...places
}: Places & { entries: readonly LogEntry[]; offer: number | null; height: number }) {
  const scroller = useRef<HTMLDivElement>(null);
  /** What the list shows while the user reads further up; null while it follows. */
  const [held, setHeld] = useState<readonly LogEntry[] | null>(null);
  const latest = useRef(entries);
  const rows = useMemo(() => drawn(held ?? entries), [held, entries]);
  useLayoutEffect(() => {
    latest.current = entries;
    const el = scroller.current;
    if (el && !held) el.scrollTop = el.scrollHeight;
  }, [entries, held, height]);
  const hold = useCallback(() => setHeld((was) => was ?? latest.current), []);
  return (
    <Box sx={{ position: 'relative', flex: 1, minHeight: 0 }}>
      <Box
        ref={scroller}
        role="log"
        aria-label="Log entries"
        aria-live="off"
        tabIndex={0}
        onScroll={(e) => {
          const el = e.currentTarget;
          if (el.scrollHeight - el.scrollTop - el.clientHeight > 4) hold();
          else setHeld(null);
        }}
        sx={{
          height: '100%',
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
        {rows.length === 0 ? <div className="quiet">Nothing logged yet.</div> : null}
        {rows.length < (held ?? entries).length ? (
          <div className="quiet">Older entries are not shown.</div>
        ) : null}
        {rows.map((e) => (
          <Row key={e.seq} entry={e} offers={e.seq === offer} onRead={hold} {...places} />
        ))}
      </Box>
      {held ? (
        <Button
          size="small"
          variant="contained"
          onClick={() => setHeld(null)}
          sx={{ position: 'absolute', right: 20, bottom: 6 }}
        >
          Jump to latest
        </Button>
      ) : null}
    </Box>
  );
}

export default memo(function LogPanel({
  height,
  onHeight,
  collapsed,
  onToggleCollapse,
  ...places
}: Places & {
  height: number;
  onHeight: (h: number) => void;
  collapsed: boolean;
  onToggleCollapse: () => void;
}) {
  const { root } = places;
  const log = useSessionLog();
  const [filter, setFilter] = useState<LogFilter>({
    kind: 'all',
    agentOnly: false,
    troubleOnly: false,
    allProjects: false,
  });
  const entries = useMemo(() => filterLog(log, filter, root), [log, filter, root]);
  const offer = useMemo(() => offersPackage(log, root), [log, root]);
  const resize = (h: number) =>
    onHeight(Math.max(MIN_HEIGHT, Math.min(window.innerHeight * 0.6, h)));
  const label = collapsed ? 'Expand log' : 'Collapse log';
  return (
    <Box
      sx={{
        flexShrink: 0,
        display: 'flex',
        flexDirection: 'column',
        height: collapsed ? 32 : height,
        maxHeight: '60vh',
        borderTop: 1,
        borderColor: 'divider',
      }}
    >
      {collapsed ? null : (
        <Box
          role="separator"
          aria-orientation="horizontal"
          aria-label="Resize log"
          aria-valuenow={Math.round(height)}
          tabIndex={0}
          onKeyDown={(e) => {
            const up = { ArrowUp: NUDGE, ArrowDown: -NUDGE }[e.key];
            if (up === undefined) return;
            e.preventDefault();
            resize(height + up);
          }}
          onPointerDown={(e) => e.currentTarget.setPointerCapture(e.pointerId)}
          onPointerMove={(e) => {
            if (!e.currentTarget.hasPointerCapture(e.pointerId)) return;
            const panel = e.currentTarget.parentElement?.getBoundingClientRect();
            if (panel) resize(panel.bottom - e.clientY);
          }}
          sx={{
            height: 6,
            flexShrink: 0,
            cursor: 'row-resize',
            '&:hover': { bgcolor: 'action.hover' },
            '&:focus-visible': { bgcolor: 'action.selected' },
          }}
        />
      )}
      <Box
        sx={{
          display: 'flex',
          alignItems: 'center',
          gap: 1,
          px: 1,
          pb: 0.5,
          flexShrink: 0,
          '& .MuiToggleButton-root': { px: 1, py: 0.25, fontSize: typeScale.caption },
        }}
      >
        <Typography variant="caption">Log ({entries.length})</Typography>
        {collapsed ? null : (
          <>
            <ToggleButtonGroup
              size="small"
              exclusive
              aria-label="Kind of entry"
              value={filter.kind}
              onChange={(_, kind: LogFilter['kind'] | null) => {
                if (kind) setFilter({ ...filter, kind });
              }}
            >
              {KINDS.map((k) => (
                <ToggleButton key={k.id} value={k.id}>
                  {k.label}
                </ToggleButton>
              ))}
            </ToggleButtonGroup>
            {TOGGLES.map(({ id, label }) => (
              <ToggleButton
                key={id}
                size="small"
                value={id}
                selected={filter[id]}
                onChange={() => setFilter({ ...filter, [id]: !filter[id] })}
              >
                {label}
              </ToggleButton>
            ))}
          </>
        )}
        <Box sx={{ flex: 1 }} />
        <Tooltip title={label}>
          <IconButton size="small" aria-label={label} onClick={onToggleCollapse}>
            {collapsed ? <ExpandLessIcon fontSize="small" /> : <ExpandMoreIcon fontSize="small" />}
          </IconButton>
        </Tooltip>
      </Box>
      {collapsed ? null : (
        <Entries
          key={JSON.stringify([root, filter])}
          entries={entries}
          offer={offer}
          height={height}
          {...places}
        />
      )}
    </Box>
  );
});
