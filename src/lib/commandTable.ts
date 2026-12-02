// commandTable.ts — the commands, one row each, in menu order.
//
// A row is the only declaration of a command: its id, where it sits in the
// menus, its label, its chord as data, when it is enabled, visible or checked,
// and what it runs. Menus, the palette, the chord matcher and chord labels
// derive from the rows (commands.ts, keymap.ts). The table is static: nothing
// in it depends on render state.

import { blocked, type ActionGroups } from './commandActions';
import type { MenuContext } from './commands';
import { baseName } from './paths';
import { pruneRecentProjects } from './recentProjects';

export type SectionId = 'file';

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
    run: (g) => g.files.closeBuffer(g.active.path),
  },
  {
    id: 'file.set-main',
    section: 'file',
    group: 'file',
    label: 'Set as Main File',
    enabled: (ctx) => ctx.isProjectFile,
    run: (g) => g.files.setMain(g.active.path),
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
