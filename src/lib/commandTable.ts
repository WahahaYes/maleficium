// commandTable.ts — the commands, one row each, in menu order.
//
// A row is the only declaration of a command: its id, where it sits in the
// menus, its label, its chord as data, when it is enabled, visible or checked,
// and what it runs. Menus, the palette, the chord matcher and chord labels
// derive from the rows (commands.ts, keymap.ts). The table is static: nothing
// in it depends on render state.

import { blocked, type ActionGroups } from './actionGroups';
import { cancelCompile } from './compile';
import type { MenuContext } from './commands';
import { emitFailure } from './events';
import { baseName } from './paths';
import { pruneRecentProjects } from './recentProjects';
import { WIDGETS_PANEL_TITLE } from './widgets.view';

/** The menus, in menu-bar order: id and title. */
export const SECTIONS = [
  ['file', 'File'],
  ['edit', 'Edit'],
  ['selection', 'Selection'],
  ['view', 'View'],
  ['tools', 'Tools'],
  ['help', 'Help'],
] as const;

export type SectionId = (typeof SECTIONS)[number][0];

/** Where focus must be for a chord to count. */
export type ChordScope = 'global' | 'outside-editor' | 'outside-text' | 'editor';

export interface Chord {
  /** `KeyboardEvent.key`, compared without regard to case. */
  key: string;
  /** Other keys that are the same chord (`+` beside `=`). */
  also?: readonly string[];
  /** Ctrl or Cmd. Must match exactly; absent means not held. */
  mod?: boolean;
  /** Must match exactly; absent means not held. */
  alt?: boolean;
  /** Must match exactly unless `'any'`; absent means not held. */
  shift?: boolean | 'any';
  /** Absent means `'global'`. */
  scope?: ChordScope;
}

/** A generated submenu row: its parent's command with an argument. */
export interface CommandItem {
  key: string;
  label: string;
  checked?: boolean;
  run: (g: ActionGroups) => unknown;
}

export interface CommandRow {
  /** `domain.verb-noun`. */
  id: string;
  section: SectionId;
  /** Rows of one group sit together in the menu; a divider separates groups. */
  group: string;
  /** Title Case, with `…` when the command opens a dialog. */
  label: string | ((ctx: MenuContext) => string);
  chord?: Chord;
  /** Absent means always enabled. */
  enabled?: (ctx: MenuContext) => boolean;
  /** Absent means always visible. */
  visible?: (ctx: MenuContext) => boolean;
  checked?: (ctx: MenuContext) => boolean;
  /** Absent on a row that only opens a submenu. */
  run?: (g: ActionGroups) => unknown;
  /** Generated submenu rows, shown before `children`. */
  items?: (ctx: MenuContext) => CommandItem[];
  /** Static submenu rows, each a command with its own id. */
  children?: readonly CommandRow[];
}

const hasProject = (ctx: MenuContext) => ctx.hasProject;
const pdfOpen = (ctx: MenuContext) => ctx.pdfOpen;
const reloadPending = (ctx: MenuContext) => ctx.reloadPending;
const editorReady = (ctx: MenuContext) => ctx.editorReady;
const hasOutline = (ctx: MenuContext) => ctx.editorReady && ctx.outlineLines.length > 0;
const idle = (ctx: MenuContext) => !ctx.compiling;

/** Outline submenus cap at 25 rows; the full outline lives in the tree column. */
const PICK_CAP = 25;

export const COMMANDS = [
  {
    id: 'file.open-project',
    section: 'file',
    group: 'open',
    label: 'Open Project…',
    chord: { key: 'o', mod: true },
    run: (g) => g.project.open(),
  },
  {
    id: 'file.recent',
    section: 'file',
    group: 'open',
    label: 'Open Recent',
    enabled: (ctx) => ctx.recentProjects.length > 0,
    items: (ctx) =>
      ctx.recentProjects.map((root) => ({
        key: root,
        label: baseName(root) || root,
        run: (g) => g.project.openRoot(root),
      })),
    children: [
      {
        id: 'file.recent-clear',
        section: 'file',
        group: 'open',
        label: 'Clear Recents',
        visible: (ctx) => ctx.recentProjects.length > 0,
        run: (g) => {
          pruneRecentProjects(() => false);
          g.project.setRecentProjects([]);
        },
      },
    ],
  },
  {
    id: 'file.quick-open',
    section: 'file',
    group: 'open',
    label: 'Go to File…',
    chord: { key: 'p', mod: true },
    enabled: hasProject,
    run: (g) => g.dialogs.palette(''),
  },
  {
    id: 'file.new-file',
    section: 'file',
    group: 'new',
    label: 'New File…',
    enabled: hasProject,
    run: (g) => {
      if (g.active.root) return g.files.handleCreate(g.active.root, 'untitled.tex');
      blocked('newFile', 'New File needs an open project', 'no-project');
    },
  },
  {
    id: 'file.new-from-template',
    section: 'file',
    group: 'new',
    label: 'New Project from Template…',
    run: (g) => g.dialogs.template('gallery'),
  },
  {
    id: 'file.save-as-template',
    section: 'file',
    group: 'new',
    label: 'Save Project as Template…',
    enabled: hasProject,
    run: (g) => g.dialogs.template('save'),
  },
  {
    id: 'file.import-template',
    section: 'file',
    group: 'new',
    label: 'Import Folder as Template…',
    run: (g) => g.dialogs.template('import'),
  },
  {
    id: 'file.save',
    section: 'file',
    group: 'file',
    label: 'Save',
    chord: { key: 's', mod: true },
    run: (g) => g.files.save(),
  },
  {
    id: 'file.close-file',
    section: 'file',
    group: 'file',
    label: 'Close File',
    chord: { key: 'w', mod: true },
    enabled: (ctx) => ctx.dirty || ctx.hasProject,
    run: (g) => {
      if (g.active.path) return g.files.closeBuffer(g.active.path);
    },
  },
  {
    id: 'file.set-main',
    section: 'file',
    group: 'file',
    label: 'Set as Main File',
    enabled: (ctx) => ctx.isProjectFile,
    run: (g) => {
      if (g.active.path) return g.files.setMain(g.active.path);
    },
  },
  {
    id: 'file.reload',
    section: 'file',
    group: 'file',
    label: 'Reload from Disk',
    visible: reloadPending,
    run: (g) => g.files.resolveExternal('reload'),
  },
  {
    id: 'file.keep-mine',
    section: 'file',
    group: 'file',
    label: 'Keep Mine',
    visible: reloadPending,
    run: (g) => g.files.resolveExternal('keep'),
  },
  {
    id: 'file.export-pdf',
    section: 'file',
    group: 'export',
    label: 'Export PDF…',
    enabled: pdfOpen,
    run: (g) => g.exporter.exportPdfAs(),
  },
  {
    id: 'file.export-zip',
    section: 'file',
    group: 'export',
    label: 'Export Project as Zip…',
    enabled: hasProject,
    run: (g) => g.exporter.exportZipAs(),
  },
  {
    id: 'file.export-bundle',
    section: 'file',
    group: 'export',
    label: 'Export Paper Bundle',
    enabled: pdfOpen,
    children: [
      {
        id: 'file.export-bundle-folder',
        section: 'file',
        group: 'export',
        label: 'Folder for Web Hosting…',
        enabled: pdfOpen,
        run: (g) => g.exporter.exportBundleAs('folder'),
      },
      {
        id: 'file.export-bundle-single-file',
        section: 'file',
        group: 'export',
        label: 'Single File for Email…',
        enabled: pdfOpen,
        run: (g) => g.exporter.exportBundleAs('single-file'),
      },
    ],
  },
  {
    id: 'file.preview-in-browser',
    section: 'file',
    group: 'export',
    label: 'Preview in Browser',
    enabled: pdfOpen,
    run: (g) => g.exporter.previewBundle(),
  },
  {
    id: 'file.clean',
    section: 'file',
    group: 'build',
    label: 'Clean Build Output',
    enabled: hasProject,
    run: (g) => g.files.handleClean(),
  },
  {
    id: 'edit.undo-delete',
    section: 'edit',
    group: 'undo',
    label: 'Undo Delete',
    enabled: (ctx) => ctx.canUndoDelete,
    run: (g) => g.files.handleUndo(),
  },
  {
    id: 'edit.find',
    section: 'edit',
    group: 'find',
    label: 'Find…',
    chord: { key: 'f', mod: true, scope: 'outside-editor' },
    enabled: editorReady,
    run: (g) => g.editor.viewport.current?.openFind(),
  },
  {
    id: 'search.find-in-project',
    section: 'edit',
    group: 'find',
    label: 'Find in Project…',
    chord: { key: 'f', mod: true, shift: true },
    enabled: hasProject,
    run: (g) => g.project.findInProject(),
  },
  {
    id: 'search.undo-replace',
    section: 'edit',
    group: 'find',
    label: 'Undo Replace',
    enabled: (ctx) => ctx.canUndoReplace,
    run: (g) => g.project.undoReplace(),
  },
  {
    id: 'history.show',
    section: 'edit',
    group: 'file',
    label: 'File History…',
    chord: { key: 'h', mod: true },
    enabled: (ctx) => ctx.historyAvailable,
    run: (g) => g.files.openHistory(),
  },
  {
    id: 'edit.rename',
    section: 'edit',
    group: 'file',
    label: 'Rename…',
    enabled: (ctx) => ctx.isProjectFile,
    run: (g) => {
      if (g.active.inProject) g.dialogs.show('rename');
      else
        blocked(
          'renameActive',
          'Rename needs a project file (open one first)',
          'not-a-project-file',
        );
    },
  },
  {
    id: 'edit.delete',
    section: 'edit',
    group: 'file',
    label: 'Delete',
    enabled: (ctx) => ctx.isProjectFile,
    run: (g) => {
      if (g.active.path) return g.files.handleDelete(g.active.path);
    },
  },
  {
    id: 'selection.select-all',
    section: 'selection',
    group: 'select',
    label: 'Select All',
    chord: { key: 'a', mod: true, scope: 'outside-text' },
    enabled: editorReady,
    run: (g) => g.editor.viewport.current?.selectAll(),
  },
  {
    id: 'selection.expand',
    section: 'selection',
    group: 'select',
    label: 'Expand Selection',
    chord: { key: 'ArrowRight', shift: true, alt: true, scope: 'editor' },
    enabled: editorReady,
    run: (g) => g.editor.viewport.current?.expandSelection(),
  },
  {
    id: 'selection.shrink',
    section: 'selection',
    group: 'select',
    label: 'Shrink Selection',
    chord: { key: 'ArrowLeft', shift: true, alt: true, scope: 'editor' },
    enabled: editorReady,
    run: (g) => g.editor.viewport.current?.shrinkSelection(),
  },
  {
    id: 'selection.go-to-line',
    section: 'selection',
    group: 'go',
    label: 'Go to Line…',
    chord: { key: 'g', mod: true },
    enabled: editorReady,
    run: (g) => g.dialogs.show('goToLine'),
  },
  {
    id: 'selection.go-to-definition',
    section: 'selection',
    group: 'go',
    label: 'Go to Definition',
    chord: { key: 'F12' },
    enabled: (ctx) => ctx.editorReady && ctx.hasProject,
    run: (g) => g.editor.goToDefinition(),
  },
  {
    id: 'selection.pick-one',
    section: 'selection',
    group: 'go',
    label: 'Go to Section…',
    enabled: hasOutline,
    items: (ctx) =>
      ctx.outlineLines.slice(0, PICK_CAP).map((o) => ({
        key: String(o.line),
        label: `${o.line}: ${o.title}`.slice(0, 60),
        run: (g) => g.editor.pickSection(o.line),
      })),
  },
  {
    id: 'selection.pick-many',
    section: 'selection',
    group: 'go',
    label: (ctx) =>
      `Pick Sections${ctx.outlinePicks.length > 0 ? ` (${ctx.outlinePicks.length})` : ''}…`,
    enabled: hasOutline,
    items: (ctx) =>
      ctx.outlineLines.slice(0, PICK_CAP).map((o) => {
        const picked = ctx.outlinePicks.includes(o.line);
        const anyPicked = ctx.outlinePicks.length > 0;
        return {
          key: String(o.line),
          label: `${picked ? '✓ ' : ''}${o.line}: ${o.title}`.slice(0, anyPicked ? 62 : 60),
          checked: anyPicked ? picked : undefined,
          run: (g) => g.editor.togglePick(o.line),
        };
      }),
  },
  {
    id: 'view.command-palette',
    section: 'view',
    group: 'palette',
    label: 'Command Palette…',
    chord: { key: 'p', mod: true, shift: true },
    run: (g) => g.dialogs.palette('>'),
  },
  {
    id: 'view.layout',
    section: 'view',
    group: 'panels',
    label: (ctx) =>
      `Layout: ${ctx.preset === 'both' ? 'Editor + Preview' : ctx.preset === 'editor' ? 'Editor Only' : ctx.preset === 'preview' ? 'Preview Only' : 'Custom'}`,
    children: [
      {
        id: 'view.preset-both',
        section: 'view',
        group: 'panels',
        label: 'Editor + Preview',
        checked: (ctx) => ctx.preset === 'both',
        run: (g) => g.shell.setPreset('both'),
      },
      {
        id: 'view.preset-editor',
        section: 'view',
        group: 'panels',
        label: 'Editor Only',
        checked: (ctx) => ctx.preset === 'editor',
        run: (g) => g.shell.setPreset('editor'),
      },
      {
        id: 'view.preset-preview',
        section: 'view',
        group: 'panels',
        label: 'Preview Only',
        checked: (ctx) => ctx.preset === 'preview',
        run: (g) => g.shell.setPreset('preview'),
      },
    ],
  },
  {
    id: 'view.toggle-tree',
    section: 'view',
    group: 'panels',
    label: 'File Tree',
    chord: { key: 'b', mod: true },
    checked: (ctx) => ctx.view.tree,
    run: (g) => g.shell.toggleTree(),
  },
  {
    id: 'view.toggle-preview',
    section: 'view',
    group: 'panels',
    label: 'Preview Pane',
    checked: (ctx) => ctx.view.preview,
    run: (g) => g.shell.togglePreview(),
  },
  {
    id: 'view.toggle-log',
    section: 'view',
    group: 'panels',
    label: 'Log Stream',
    checked: (ctx) => !ctx.logCollapsed,
    run: (g) => g.shell.toggleLog(),
  },
  {
    id: 'view.toggle-outline',
    section: 'view',
    group: 'panels',
    label: 'Outline',
    checked: (ctx) => ctx.outlineVisible,
    run: (g) => g.shell.toggleOutline(),
  },
  {
    id: 'view.widgets',
    section: 'view',
    group: 'panels',
    label: WIDGETS_PANEL_TITLE,
    enabled: hasProject,
    run: (g) => g.dialogs.widgets(),
  },
  {
    id: 'view.zoom',
    section: 'view',
    group: 'preview',
    label: 'Zoom',
    enabled: pdfOpen,
    children: [
      {
        id: 'view.zoom-in',
        section: 'view',
        group: 'preview',
        label: 'Zoom In',
        chord: { key: '=', also: ['+'], mod: true, shift: 'any' },
        enabled: pdfOpen,
        run: (g) => g.compile.zoom('in'),
      },
      {
        id: 'view.zoom-out',
        section: 'view',
        group: 'preview',
        label: 'Zoom Out',
        chord: { key: '-', also: ['_'], mod: true, shift: 'any' },
        enabled: pdfOpen,
        run: (g) => g.compile.zoom('out'),
      },
      {
        id: 'view.zoom-fit-width',
        section: 'view',
        group: 'preview',
        label: 'Fit Width',
        chord: { key: '0', mod: true },
        enabled: pdfOpen,
        run: (g) => g.compile.zoom('fit-width'),
      },
      {
        id: 'view.zoom-fit-page',
        section: 'view',
        group: 'preview',
        label: 'Fit Page',
        enabled: pdfOpen,
        run: (g) => g.compile.zoom('fit-page'),
      },
    ],
  },
  {
    id: 'view.theme',
    section: 'view',
    group: 'appearance',
    label: (ctx) => `Theme: ${ctx.theme === 'dark' ? 'Dark' : 'Light'}`,
    children: [
      {
        id: 'view.theme-dark',
        section: 'view',
        group: 'appearance',
        label: 'Dark',
        checked: (ctx) => ctx.theme === 'dark',
        run: (g) => g.appearance.setTheme('dark'),
      },
      {
        id: 'view.theme-light',
        section: 'view',
        group: 'appearance',
        label: 'Light',
        checked: (ctx) => ctx.theme === 'light',
        run: (g) => g.appearance.setTheme('light'),
      },
    ],
  },
  {
    id: 'view.density',
    section: 'view',
    group: 'appearance',
    label: (ctx) => `Density: ${ctx.density === 'compact' ? 'Compact' : 'Comfortable'}`,
    children: [
      {
        id: 'view.density-comfortable',
        section: 'view',
        group: 'appearance',
        label: 'Comfortable',
        checked: (ctx) => ctx.density === 'comfortable',
        run: (g) => g.appearance.setDensity('comfortable'),
      },
      {
        id: 'view.density-compact',
        section: 'view',
        group: 'appearance',
        label: 'Compact',
        checked: (ctx) => ctx.density === 'compact',
        run: (g) => g.appearance.setDensity('compact'),
      },
    ],
  },
  {
    id: 'appearance.settings',
    section: 'view',
    group: 'appearance',
    label: 'Settings…',
    run: (g) => g.dialogs.show('settings'),
  },
  {
    id: 'tools.compile',
    section: 'tools',
    group: 'compile',
    label: 'Compile',
    chord: { key: 'r', mod: true },
    enabled: idle,
    run: (g) => g.compile.compile(),
  },
  {
    id: 'tools.compile-file',
    section: 'tools',
    group: 'compile',
    label: 'Compile This File',
    enabled: (ctx) => !ctx.compiling && ctx.isProjectFile,
    run: (g) => {
      if (g.active.path) return g.compile.handleCompileFile(g.active.path);
    },
  },
  {
    id: 'tools.cancel',
    section: 'tools',
    group: 'compile',
    label: 'Cancel Compile',
    enabled: (ctx) => ctx.compiling,
    run: () => {
      void cancelCompile().catch((e) =>
        emitFailure('compile', 'user', 'cancel failed', e, { action: 'compile.cancel-failed' }),
      );
    },
  },
  {
    id: 'tools.auto-compile',
    section: 'tools',
    group: 'compile',
    label: 'Auto-Compile on Save',
    checked: (ctx) => ctx.autoCompile,
    run: (g) => g.compile.setAutoCompile(!g.compile.autoCompile),
  },
  {
    id: 'tools.make-offline',
    section: 'tools',
    group: 'project',
    label: 'Make Available Offline',
    enabled: (ctx) => !ctx.compiling && ctx.hasProject,
    run: (g) => g.compile.makeOffline(),
  },
  {
    id: 'tools.precheck-warnings',
    section: 'tools',
    group: 'project',
    label: 'Show Pre-compile Warnings',
    enabled: (ctx) => ctx.precheckCount > 0,
    run: (g) => g.compile.openPrecheck(),
  },
  {
    id: 'tools.forward-sync',
    section: 'tools',
    group: 'sync',
    label: 'Forward SyncTeX',
    chord: { key: 'j', mod: true, alt: true },
    enabled: (ctx) => ctx.pdfOpen && !ctx.compiling,
    run: (g) => g.compile.forwardSync(),
  },
  {
    id: 'help.shortcuts',
    section: 'help',
    group: 'help',
    label: 'Keyboard Shortcuts',
    chord: { key: '?', shift: 'any', scope: 'outside-text' },
    run: (g) => g.dialogs.show('shortcuts'),
  },
  {
    id: 'help.welcome',
    section: 'help',
    group: 'help',
    label: 'Welcome',
    run: (g) => g.project.openWelcome(),
  },
  {
    id: 'help.about',
    section: 'help',
    group: 'about',
    label: 'About Maleficium',
    run: (g) => g.dialogs.show('about'),
  },
] as const satisfies readonly CommandRow[];

type IdsOf<R> = R extends { readonly id: infer I }
  ? | I
    | (R extends { readonly children: infer C extends readonly unknown[] }
        ? IdsOf<C[number]>
        : never)
  : never;

/** The id of every row in the table, submenu rows included. */
export type TableCommandId = IdsOf<(typeof COMMANDS)[number]>;

/** A row with its id known to be the table's. */
export type TableRow = Omit<CommandRow, 'id' | 'children'> & {
  id: TableCommandId;
  children?: readonly TableRow[];
};

/** The table's rows, typed by the ids it declares. */
export const ROWS: readonly TableRow[] = COMMANDS;

/** Every row, a submenu's static rows after their parent. */
export function allRows(rows: readonly TableRow[] = ROWS): TableRow[] {
  return rows.flatMap((r) => [r, ...allRows(r.children ?? [])]);
}
