// actionGroups.ts — what the command table's rows run against: the app's
// actions in groups. Each group is a slice App already holds (mostly a hook's
// return value, passed whole), so a command reaches its group, not a flat deps
// list. Also the dialog names and the `blocked` event for refused commands.

import type { ViewPreset } from './commands';
import type { Density } from './theme';
import type { ZoomAction } from './zoom';
import { emit } from './events';
import type { CommandBlockedReason } from './generated/events';

/** Modal dialogs the menus open; one shows at a time. */
export type AppDialog = 'shortcuts' | 'settings' | 'about' | 'goToLine' | 'rename';

/** The editor bridge the Selection commands drive (EditorViewportHandle). */
interface Viewport {
  openFind(): void;
  selectAll(): void;
  expandSelection(): void;
  shrinkSelection(): void;
}

type Run = () => unknown;

export interface ActionGroups {
  /** The active file (null when none is open), and whether it lives inside the open project. */
  active: { path: string | null; inProject: boolean; root: string | null };
  /** useShellLayout. */
  shell: {
    setPreset: (p: Exclude<ViewPreset, 'custom'>) => void;
    toggleTree: Run;
    togglePreview: Run;
    toggleLog: Run;
    toggleOutline: Run;
  };
  appearance: { setTheme: (m: 'dark' | 'light') => void; setDensity: (d: Density) => void };
  /** useProjectTree plus project-wide search. */
  project: {
    open: Run;
    openRoot: (root: string) => unknown;
    openWelcome: Run;
    setRecentProjects: (r: string[]) => void;
    findInProject: Run;
    undoReplace: Run;
  };
  /** Buffers, save, file ops (useFileOps), main file, history. */
  files: {
    handleCreate: (dir: string, name: string) => unknown;
    handleDelete: (path: string) => unknown;
    handleClean: Run;
    handleUndo: Run;
    closeBuffer: (path: string) => unknown;
    save: Run;
    setMain: (path: string) => unknown;
    resolveExternal: (choice: 'reload' | 'keep') => unknown;
    openHistory: Run;
  };
  editor: {
    /** The mounted editor's handle, read when a command runs. */
    viewport: { readonly current: Viewport | null };
    goToDefinition: Run;
    pickSection: (line: number) => void;
    togglePick: (line: number) => void;
  };
  /** useCompileRunner plus the preview's SyncTeX and zoom. */
  compile: {
    compile: Run;
    handleCompileFile: (path: string) => unknown;
    makeOffline: Run;
    openPrecheck: Run;
    autoCompile: boolean;
    setAutoCompile: (on: boolean) => void;
    forwardSync: Run;
    zoom: (a: ZoomAction) => void;
  };
  /** useExport. */
  exporter: {
    exportPdfAs: Run;
    exportZipAs: Run;
    exportBundleAs: (kind: 'folder' | 'single-file') => unknown;
    previewBundle: Run;
  };
  /** Dialogs and panels: one modal, the palette (by prefix), templates, widgets. */
  dialogs: {
    show: (d: AppDialog) => void;
    palette: (prefix: '' | '>') => void;
    template: (mode: 'gallery' | 'save' | 'import') => void;
    widgets: Run;
  };
}

export function blocked(command: string, message: string, reason: CommandBlockedReason) {
  emit({
    scope: 'fs',
    kind: 'warn',
    actor: 'user',
    message,
    event: { action: 'command.blocked', command, reason },
  });
}
