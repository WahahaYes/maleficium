// actionGroups.ts — what the command table's rows run against: the app's
// actions in groups. Each group is a slice App already holds (mostly a hook's
// return value, passed whole), so a command reaches its group, not a flat deps
// list. Also the dialog names.

import type { ViewPreset } from './commands';
import type { ProjectFile } from './projectFile';
import type { Density } from './theme';
import type { ZoomAction } from './zoom';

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
  app: { quit: Run };
  /** The active file (null when none is open), and the open project's folder. */
  active: { path: ProjectFile | null; root: ProjectFile | null };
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
    handleCreate: (dir: ProjectFile, name: string) => unknown;
    handleDelete: (path: ProjectFile) => unknown;
    handleClean: Run;
    handleUndo: Run;
    closeBuffer: (path: ProjectFile) => unknown;
    save: Run;
    setMain: (path: ProjectFile) => unknown;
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
  /** useCompile plus the preview's SyncTeX and zoom. */
  compile: {
    compile: Run;
    cancel: () => Promise<void>;
    handleCompileFile: (path: ProjectFile) => unknown;
    openPrecheck: Run;
    autoCompile: boolean;
    setAutoCompile: (on: boolean) => void;
    forwardSync: Run;
    zoom: (a: ZoomAction) => void;
  };
  /** useTexFiles. */
  texFiles: { remove: Run };
  /** useExport. */
  exporter: {
    exportPdfAs: Run;
    exportZipAs: Run;
    exportBundleAs: (kind: 'folder' | 'single-file') => unknown;
    previewBundle: Run;
  };
  /** Dialogs: one modal, the palette (by prefix), templates. */
  dialogs: {
    show: (d: AppDialog) => void;
    palette: (prefix: '' | '>') => void;
    template: (open: boolean) => void;
  };
}
