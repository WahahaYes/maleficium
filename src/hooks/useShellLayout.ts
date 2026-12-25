import { useCallback, useEffect, useState } from 'react';
import { DEVICE_PREF_KEYS, store } from '../lib/app-store';
import { presetOf } from '../lib/commands';

export interface PaneLayout {
  editorRatio: number;
  logHeight: number;
  sideWidth: number;
}

const DEFAULT_LAYOUT: PaneLayout = { editorRatio: 0.6, logHeight: 160, sideWidth: 260 };
const clampRatio = (r: number) => Math.min(0.8, Math.max(0.2, r));
export const clampSideWidth = (w: number) => Math.min(520, Math.max(200, w));
const clampLogHeight = (h: number) => Math.min(600, Math.max(80, h));
const NUDGE = 20;
export const dragSideWidth = (w: number, dx: number) => clampSideWidth(w + dx);
export const nudgeSideWidth = (w: number, dir: number) => clampSideWidth(w + dir * NUDGE);

export function parseLayout(raw: string | null | undefined): PaneLayout {
  if (!raw) return DEFAULT_LAYOUT;
  try {
    const j = JSON.parse(raw) as Partial<PaneLayout>;
    return {
      editorRatio: typeof j.editorRatio === 'number' ? clampRatio(j.editorRatio) : 0.6,
      logHeight: typeof j.logHeight === 'number' ? clampLogHeight(j.logHeight) : 160,
      sideWidth: typeof j.sideWidth === 'number' ? clampSideWidth(j.sideWidth) : 260,
    };
  } catch {
    return DEFAULT_LAYOUT; // corrupted prefs: defaults win
  }
}

// Which panes are showing and how the space is split. The View menu presets
// own the visibility booleans; the split ratios persist per device.
export function useShellLayout() {
  const [treeVisible, setTreeVisible] = useState(true);
  const [editorVisible, setEditorVisible] = useState(true);
  const [previewOpen, setPreviewOpen] = useState(true);
  const [previewCollapsed, setPreviewCollapsed] = useState(false);
  const [logCollapsed, setLogCollapsed] = useState(false);
  const [outlineVisible, setOutlineVisible] = useState(true);
  const [layout, setLayout] = useState(() => parseLayout(store().get(DEVICE_PREF_KEYS.layout)));
  useEffect(() => {
    store().set(DEVICE_PREF_KEYS.layout, JSON.stringify(layout));
  }, [layout]);

  const setPreset = useCallback((preset: 'both' | 'editor' | 'preview') => {
    setTreeVisible(preset === 'both');
    setEditorVisible(preset !== 'preview');
    setPreviewOpen(preset !== 'editor');
    if (preset !== 'editor') setPreviewCollapsed(false);
  }, []);
  const showPreview = useCallback(() => {
    setPreviewOpen(true);
    setPreviewCollapsed(false);
  }, []);
  const togglePreview = useCallback(() => {
    setPreviewOpen((v) => !v);
    setPreviewCollapsed(false);
  }, []);
  const toggleTree = useCallback(() => setTreeVisible((v) => !v), []);
  const toggleLog = useCallback(() => setLogCollapsed((c) => !c), []);
  const toggleOutline = useCallback(() => setOutlineVisible((v) => !v), []);
  const collapsePreview = useCallback(() => setPreviewCollapsed(true), []);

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
    editorVisible,
    previewOpen,
    previewCollapsed,
    previewVisible: previewOpen && !previewCollapsed,
    logCollapsed,
    outlineVisible,
    layout,
    preset: presetOf({ tree: treeVisible, editor: editorVisible, preview: previewOpen }),
    view: { tree: treeVisible, editor: editorVisible, preview: previewOpen },
    setTreeVisible,
    setLogCollapsed,
    setPreset,
    showPreview,
    togglePreview,
    toggleTree,
    toggleLog,
    toggleOutline,
    collapsePreview,
    dragSplitter,
    nudgeSplitter,
    dragSide,
    nudgeSide,
    dragLog,
    nudgeLog,
  };
}
