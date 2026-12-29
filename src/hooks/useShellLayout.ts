import { useCallback, useEffect, useState } from 'react';
import { readPref, writePref } from '../lib/prefs';

interface PaneLayout {
  editorRatio: number;
  logHeight: number;
  sideWidth: number;
}

const DEFAULT_LAYOUT: PaneLayout = { editorRatio: 0.6, logHeight: 160, sideWidth: 260 };
const clampRatio = (r: number) => Math.min(0.8, Math.max(0.2, r));
const clampSideWidth = (w: number) => Math.min(520, Math.max(200, w));
const clampLogHeight = (h: number) => Math.min(600, Math.max(80, h));
const NUDGE = 20;
const dragSideWidth = (w: number, dx: number) => clampSideWidth(w + dx);
const nudgeSideWidth = (w: number, dir: number) => clampSideWidth(w + dir * NUDGE);

/** The stored split merged over the default one. */
function loadLayout(): PaneLayout {
  try {
    const stored = JSON.parse(readPref('layout') ?? '{}') as Partial<PaneLayout>;
    return { ...DEFAULT_LAYOUT, ...stored };
  } catch {
    return DEFAULT_LAYOUT;
  }
}

// Which panes are showing and how the space is split. The split persists per
// device.
export function useShellLayout() {
  const [treeVisible, setTreeVisible] = useState(true);
  const [previewVisible, setPreviewVisible] = useState(true);
  const [logCollapsed, setLogCollapsed] = useState(false);
  /** The entry the log has yet to scroll to. */
  const [logShows, setLogShows] = useState<number | null>(null);
  const [outlineVisible, setOutlineVisible] = useState(true);
  const [layout, setLayout] = useState(loadLayout);
  useEffect(() => {
    writePref('layout', JSON.stringify(layout));
  }, [layout]);

  const togglePreview = useCallback(() => setPreviewVisible((v) => !v), []);
  const toggleTree = useCallback(() => setTreeVisible((v) => !v), []);
  const toggleLog = useCallback(() => setLogCollapsed((c) => !c), []);
  const showInLog = useCallback((seq: number) => {
    setLogCollapsed(false);
    setLogShows(seq);
  }, []);
  const logShown = useCallback(() => setLogShows(null), []);
  const toggleOutline = useCallback(() => setOutlineVisible((v) => !v), []);

  const dragSplitter = useCallback(
    (dx: number) =>
      setLayout((l) => ({
        ...l,
        editorRatio: clampRatio(l.editorRatio + dx / (window.innerWidth || 1000)),
      })),
    [],
  );
  const nudgeSplitter = useCallback(
    (dir: number) =>
      setLayout((l) => ({ ...l, editorRatio: clampRatio(l.editorRatio + dir * 0.05) })),
    [],
  );
  const dragSide = useCallback(
    (dx: number) => setLayout((l) => ({ ...l, sideWidth: dragSideWidth(l.sideWidth, dx) })),
    [],
  );
  const nudgeSide = useCallback(
    (dir: number) => setLayout((l) => ({ ...l, sideWidth: nudgeSideWidth(l.sideWidth, dir) })),
    [],
  );
  /** The log's splitter is above it: dragged down, the log gets lower. */
  const dragLog = useCallback(
    (dy: number) =>
      setLayout((l) => ({
        ...l,
        logHeight: clampLogHeight(Math.min(window.innerHeight * 0.6, l.logHeight - dy)),
      })),
    [],
  );
  const nudgeLog = useCallback((dir: number) => dragLog(dir * NUDGE), [dragLog]);

  return {
    treeVisible,
    previewVisible,
    logCollapsed,
    logShows,
    logShown,
    outlineVisible,
    layout,
    setTreeVisible,
    togglePreview,
    toggleTree,
    toggleLog,
    showInLog,
    toggleOutline,
    dragSplitter,
    nudgeSplitter,
    dragSide,
    nudgeSide,
    dragLog,
    nudgeLog,
  };
}
