// actionGroups.ts — what the command table's rows run against: the app's
// actions in groups. Each group is a slice App already holds (mostly a hook's
// return value, passed whole), so a command reaches its group, not a flat deps
// list. Also the dialog names.

import type { ProjectFile } from './projectFile';
import type { ZoomAction } from './zoom';

/** Modal dialogs the menus open; one shows at a time. */
export type AppDialog = 'shortcuts' | 'settings' | 'about' | 'goToLine' | 'name';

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
    toggleTree: Run;
    togglePreview: Run;
    toggleLog: Run;
    toggleOutline: Run;
  };
  appearance: { setTheme: (m: 'dark' | 'light') => void };
  /** useProject plus project-wide search. */
  project: {
    open: Run;
    openRoot: (root: string) => unknown;
    openWelcome: Run;
    clearRecents: Run;
    findInProject: Run;
    undoReplace: Run;
  };
  /** The main file and history. */
  files: {
    clean: Run;
    save: Run;
    setMain: (path: ProjectFile) => unknown;
    openHistory: Run;
  };
  editor: {
    /** The mounted editor's handle, read when a command runs. */
    viewport: { readonly current: Viewport | null };
    goToDefinition: Run;
  };
  /** useCompile plus the preview's SyncTeX and zoom. */
  compile: {
    compile: Run;
    cancel: () => Promise<void>;
    handleCompileFile: (path: ProjectFile) => unknown;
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
    exportBundleAs: Run;
    previewBundle: Run;
  };
  /** Dialogs: one modal, the palette (by prefix), templates. */
  dialogs: {
    show: (d: AppDialog) => void;
    name: (does: 'create' | 'rename', at: ProjectFile) => void;
    palette: (prefix: '' | '>') => void;
    template: (open: boolean) => void;
  };
}
