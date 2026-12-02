// commands.ts — the menus, built from the commands. Menus, buttons, chords,
// and tools invoke these entries; no handler lives only inside a component.
//
// The File section's commands are rows of the command table
// (commandTable.ts); the other sections are declared here. Ids are
// `domain.verb-noun`; labels are Title Case (`…` iff dialog); destructive
// commands confirm via dialog; every visible row runs.

import type { ZoomAction } from './zoom';
import { commandActions, type ActionGroups } from './commandActions';
import { ROWS, type SectionId, type TableCommandId, type TableRow } from './commandTable';
import { chordLabel } from './keymap';
export type CommandId =
  | TableCommandId
  | 'edit.undo-delete'
  | 'edit.find'
  | 'search.find-in-project'
  | 'search.undo-replace'
  | 'history.show'
  | 'view.command-palette'
  | 'edit.rename'
  | 'edit.delete'
  | 'selection.select-all'
  | 'selection.expand'
  | 'selection.shrink'
  | 'selection.go-to-line'
  | 'selection.go-to-definition'
  | 'selection.pick-one'
  | 'selection.pick-many'
  | 'view.layout'
  | 'view.preset-both'
  | 'view.preset-editor'
  | 'view.preset-preview'
  | 'view.toggle-tree'
  | 'view.toggle-preview'
  | 'view.toggle-log'
  | 'view.toggle-outline'
  | 'view.widgets'
  | 'view.theme'
  | 'view.theme-dark'
  | 'view.theme-light'
  | 'view.density'
  | 'view.density-comfortable'
  | 'view.density-compact'
  | 'view.zoom'
  | 'view.zoom-in'
  | 'view.zoom-out'
  | 'view.zoom-fit-width'
  | 'view.zoom-fit-page'
  | 'appearance.settings'
  | 'tools.compile'
  | 'tools.compile-file'
  | 'tools.make-offline'
  | 'tools.precheck-warnings'
  | 'tools.auto-compile'
  | 'tools.cancel'
  | 'tools.forward-sync'
  | 'help.shortcuts'
  | 'help.about'
  | 'help.welcome';

export type ViewPreset = 'both' | 'editor' | 'preview' | 'custom';
export type ViewState = { tree: boolean; editor: boolean; preview: boolean };

export function presetOf(v: ViewState): ViewPreset {
  if (v.tree && v.editor && v.preview) return 'both';
  if (!v.tree && v.editor && !v.preview) return 'editor';
  if (!v.tree && !v.editor && v.preview) return 'preview';
  return 'custom';
}

import type { Density } from './theme';
import { WIDGETS_PANEL_TITLE } from './widgets.view';

export interface MenuContext {
  hasProject: boolean;
  /** Active file lives inside the project (enables Set-main/Rename/Delete). */
  isProjectFile: boolean;
  dirty: boolean;
  compiling: boolean;
  /** Compile on save is on. */
  autoCompile: boolean;
  /** Pre-compile findings of the latest run. */
  precheckCount: number;
  pdfOpen: boolean;
  /** Live editor mounted (viewport bridge assigned) — Selection enabled. */
  editorReady: boolean;
  view: ViewState;
  preset: ViewPreset;
  logCollapsed: boolean;
  outlineVisible: boolean;
  /** Outline section lines for the Go to Section and Pick Sections submenus. */
  outlineLines: { line: number; title: string }[];
  /** Currently multi-picked outline lines. */
  outlinePicks: number[];
  canUndoDelete: boolean;
  /** The last project replace can still be undone. */
  canUndoReplace: boolean;
  /** Revisions are listable for the active file (project file, store reachable). */
  historyAvailable: boolean;
  reloadPending: boolean;
  theme: 'dark' | 'light';
  density: Density;
  /** Most-recent-first project roots for File > Open Recent. */
  recentProjects: string[];
}

export interface CommandActions {
  undoDelete: () => void;
  findInFile: () => void;
  findInProject: () => void;
  commandPalette: () => void;
  undoReplace: () => void;
  showHistory: () => void;
  showSettings: () => void;
  renameActive: () => void;
  deleteActive: () => void;
  selectAll: () => void;
  expandSelection: () => void;
  shrinkSelection: () => void;
  goToLine: () => void;
  goToDefinition: () => void;
  /** Choose-1-from-N: jump to one outline section. */
  pickOutlineSection: (line: number) => void;
  /** Choose-N: toggle outline entries as a multi-pick set. */
  toggleOutlinePick: (line: number) => void;
  setPreset: (p: Exclude<ViewPreset, 'custom'>) => void;
  toggleTree: () => void;
  togglePreview: () => void;
  toggleLog: () => void;
  toggleOutline: () => void;
  setTheme: (m: 'dark' | 'light') => void;
  setDensity: (d: Density) => void;
  zoomPreview: (a: ZoomAction) => void;
  compile: () => void;
  compileFile: () => void;
  makeOffline: () => void;
  showPrecheck: () => void;
  showWidgets: () => void;
  toggleAutoCompile: () => void;
  showWelcome: () => void;
  cancelCompile: () => void;
  forwardSync: () => void;
  showShortcuts: () => void;
  showAbout: () => void;
}

export interface MenuCommand {
  id: CommandId;
  label: string;
  /** Rows of one group sit together; a divider separates groups. */
  group?: string;
  accelerator?: string;
  checked?: boolean;
  enabled: boolean;
  visible?: boolean;
  /** Nested submenu — renders a flyout instead of running an action. */
  children?: MenuCommand[];
  run?: () => void | Promise<void>;
}

export interface MenuSection {
  id: string;
  title: string;
  commands: MenuCommand[];
}

const SECTION_TITLES: Record<SectionId, string> = { file: 'File' };

function menuCommand(row: TableRow, ctx: MenuContext, g: ActionGroups): MenuCommand {
  const run = row.run;
  const children = [
    ...(row.items?.(ctx) ?? []).map((item): MenuCommand => ({
      id: row.id,
      label: item.label,
      checked: item.checked,
      enabled: true,
      run: () => void item.run(g),
    })),
    ...(row.children ?? [])
      .filter((child) => child.visible?.(ctx) ?? true)
      .map((child) => menuCommand(child, ctx, g)),
  ];
  return {
    id: row.id,
    group: row.group,
    label: typeof row.label === 'string' ? row.label : row.label(ctx),
    accelerator: row.chord && chordLabel(row.chord),
    checked: row.checked?.(ctx),
    enabled: row.enabled?.(ctx) ?? true,
    visible: row.visible?.(ctx),
    children: row.items || row.children ? children : undefined,
    run: run && (() => void run(g)),
  };
}

/** One menu section built from the table's rows for it. */
function tableSection(id: SectionId, ctx: MenuContext, g: ActionGroups): MenuSection {
  return {
    id,
    title: SECTION_TITLES[id],
    commands: ROWS.filter((row) => row.section === id).map((row) => menuCommand(row, ctx, g)),
  };
}

/**
 * The menus. The File section comes from the command table; `a` binds the
 * sections still built here and defaults to the app's own binding of `g`.
 */
export function buildMenus(
  ctx: MenuContext,
  g: ActionGroups,
  a: CommandActions = commandActions(g),
): MenuSection[] {
  // Outline submenus cap at 25 rows; the full outline lives in the tree column.
  const PICK_CAP = 25;
  return [
    tableSection('file', ctx, g),
    {
      id: 'edit',
      title: 'Edit',
      commands: [
        {
          id: 'edit.undo-delete',
          label: 'Undo Delete',
          enabled: ctx.canUndoDelete,
          run: a.undoDelete,
        },
        {
          id: 'edit.find',
          label: 'Find…',
          accelerator: 'Ctrl+F',
          enabled: ctx.editorReady,
          run: a.findInFile,
        },
        {
          id: 'search.find-in-project',
          label: 'Find in Project…',
          accelerator: 'Ctrl+Shift+F',
          enabled: ctx.hasProject,
          run: a.findInProject,
        },
        {
          id: 'search.undo-replace',
          label: 'Undo Replace',
          enabled: ctx.canUndoReplace,
          run: a.undoReplace,
        },
        {
          id: 'history.show',
          label: 'File History…',
          accelerator: 'Ctrl+H',
          enabled: ctx.historyAvailable,
          run: a.showHistory,
        },
        { id: 'edit.rename', label: 'Rename…', enabled: ctx.isProjectFile, run: a.renameActive },
        { id: 'edit.delete', label: 'Delete', enabled: ctx.isProjectFile, run: a.deleteActive },
      ],
    },
    {
      id: 'selection',
      title: 'Selection',
      commands: [
        {
          id: 'selection.select-all',
          label: 'Select All',
          accelerator: 'Ctrl+A',
          enabled: ctx.editorReady,
          run: a.selectAll,
        },
        {
          id: 'selection.expand',
          label: 'Expand Selection',
          accelerator: 'Shift+Alt+Right',
          enabled: ctx.editorReady,
          run: a.expandSelection,
        },
        {
          id: 'selection.shrink',
          label: 'Shrink Selection',
          accelerator: 'Shift+Alt+Left',
          enabled: ctx.editorReady,
          run: a.shrinkSelection,
        },
        {
          id: 'selection.go-to-line',
          label: 'Go to Line…',
          accelerator: 'Ctrl+G',
          enabled: ctx.editorReady,
          run: a.goToLine,
        },
        {
          id: 'selection.go-to-definition',
          label: 'Go to Definition',
          accelerator: 'F12',
          enabled: ctx.editorReady && ctx.hasProject,
          run: a.goToDefinition,
        },
        {
          id: 'selection.pick-one',
          label: 'Go to Section…',
          enabled: ctx.editorReady && ctx.outlineLines.length > 0,
          children: ctx.outlineLines.slice(0, PICK_CAP).map((o) => ({
            id: 'selection.pick-one' as const,
            label: `${o.line}: ${o.title}`.slice(0, 60),
            enabled: true,
            run: () => a.pickOutlineSection(o.line),
          })),
        },
        {
          id: 'selection.pick-many',
          label: `Pick Sections${ctx.outlinePicks.length > 0 ? ` (${ctx.outlinePicks.length})` : ''}…`,
          enabled: ctx.editorReady && ctx.outlineLines.length > 0,
          children:
            ctx.outlinePicks.length > 0
              ? ctx.outlineLines.slice(0, PICK_CAP).map((o) => ({
                  id: 'selection.pick-many' as const,
                  label:
                    `${ctx.outlinePicks.includes(o.line) ? '✓ ' : ''}${o.line}: ${o.title}`.slice(
                      0,
                      62,
                    ),
                  checked: ctx.outlinePicks.includes(o.line),
                  enabled: true,
                  run: () => a.toggleOutlinePick(o.line),
                }))
              : ctx.outlineLines.slice(0, PICK_CAP).map((o) => ({
                  id: 'selection.pick-many' as const,
                  label: `${o.line}: ${o.title}`.slice(0, 60),
                  enabled: true,
                  run: () => a.toggleOutlinePick(o.line),
                })),
        },
      ],
    },
    {
      id: 'view',
      title: 'View',
      commands: [
        {
          id: 'view.command-palette',
          label: 'Command Palette…',
          accelerator: 'Ctrl+Shift+P',
          enabled: true,
          run: a.commandPalette,
        },
        {
          id: 'view.layout',
          label: `Layout: ${ctx.preset === 'both' ? 'Editor + Preview' : ctx.preset === 'editor' ? 'Editor Only' : ctx.preset === 'preview' ? 'Preview Only' : 'Custom'}`,
          enabled: true,
          children: (['both', 'editor', 'preview'] as const).map((p) => ({
            id: (
              {
                both: 'view.preset-both',
                editor: 'view.preset-editor',
                preview: 'view.preset-preview',
              } as const
            )[p],
            label:
              p === 'both' ? 'Editor + Preview' : p === 'editor' ? 'Editor Only' : 'Preview Only',
            checked: ctx.preset === p,
            enabled: true,
            run: () => a.setPreset(p),
          })),
        },
        {
          id: 'view.toggle-tree',
          label: 'File Tree',
          accelerator: 'Ctrl+B',
          checked: ctx.view.tree,
          enabled: true,
          run: a.toggleTree,
        },
        {
          id: 'view.toggle-preview',
          label: 'Preview Pane',
          checked: ctx.view.preview,
          enabled: true,
          run: a.togglePreview,
        },
        {
          id: 'view.toggle-log',
          label: 'Log Stream',
          checked: !ctx.logCollapsed,
          enabled: true,
          run: a.toggleLog,
        },
        {
          id: 'view.toggle-outline',
          label: 'Outline',
          checked: ctx.outlineVisible,
          enabled: true,
          run: a.toggleOutline,
        },
        {
          id: 'view.widgets',
          label: WIDGETS_PANEL_TITLE,
          enabled: ctx.hasProject,
          run: a.showWidgets,
        },
        {
          id: 'view.theme',
          label: `Theme: ${ctx.theme === 'dark' ? 'Dark' : 'Light'}`,
          enabled: true,
          children: [
            {
              id: 'view.theme-dark',
              label: 'Dark',
              checked: ctx.theme === 'dark',
              enabled: true,
              run: () => a.setTheme('dark'),
            },
            {
              id: 'view.theme-light',
              label: 'Light',
              checked: ctx.theme === 'light',
              enabled: true,
              run: () => a.setTheme('light'),
            },
          ],
        },
        {
          id: 'view.density',
          label: `Density: ${ctx.density === 'compact' ? 'Compact' : 'Comfortable'}`,
          enabled: true,
          children: [
            {
              id: 'view.density-comfortable',
              label: 'Comfortable',
              checked: ctx.density === 'comfortable',
              enabled: true,
              run: () => a.setDensity('comfortable'),
            },
            {
              id: 'view.density-compact',
              label: 'Compact',
              checked: ctx.density === 'compact',
              enabled: true,
              run: () => a.setDensity('compact'),
            },
          ],
        },
        {
          id: 'view.zoom',
          label: 'Zoom',
          enabled: ctx.pdfOpen,
          children: [
            {
              id: 'view.zoom-in',
              label: 'Zoom In',
              accelerator: 'Ctrl+=',
              enabled: ctx.pdfOpen,
              run: () => a.zoomPreview('in'),
            },
            {
              id: 'view.zoom-out',
              label: 'Zoom Out',
              accelerator: 'Ctrl+-',
              enabled: ctx.pdfOpen,
              run: () => a.zoomPreview('out'),
            },
            {
              id: 'view.zoom-fit-width',
              label: 'Fit Width',
              accelerator: 'Ctrl+0',
              enabled: ctx.pdfOpen,
              run: () => a.zoomPreview('fit-width'),
            },
            {
              id: 'view.zoom-fit-page',
              label: 'Fit Page',
              enabled: ctx.pdfOpen,
              run: () => a.zoomPreview('fit-page'),
            },
          ],
        },
        {
          id: 'appearance.settings',
          label: 'Settings…',
          enabled: true,
          run: a.showSettings,
        },
      ],
    },
    {
      id: 'tools',
      title: 'Tools',
      commands: [
        {
          id: 'tools.compile',
          label: 'Compile',
          accelerator: 'Ctrl+R',
          enabled: !ctx.compiling,
          run: a.compile,
        },
        {
          id: 'tools.compile-file',
          label: 'Compile This File',
          enabled: !ctx.compiling && ctx.isProjectFile,
          run: a.compileFile,
        },
        {
          id: 'tools.auto-compile',
          label: 'Auto-Compile on Save',
          checked: ctx.autoCompile,
          enabled: true,
          run: a.toggleAutoCompile,
        },
        {
          id: 'tools.make-offline',
          label: 'Make Available Offline',
          enabled: !ctx.compiling && ctx.hasProject,
          run: a.makeOffline,
        },
        {
          id: 'tools.precheck-warnings',
          label: 'Show Pre-compile Warnings',
          enabled: ctx.precheckCount > 0,
          run: a.showPrecheck,
        },
        {
          id: 'tools.cancel',
          label: 'Cancel Compile',
          enabled: ctx.compiling,
          run: a.cancelCompile,
        },
        {
          id: 'tools.forward-sync',
          label: 'Forward SyncTeX',
          accelerator: 'Ctrl+Alt+J',
          enabled: ctx.pdfOpen && !ctx.compiling,
          run: a.forwardSync,
        },
      ],
    },
    {
      id: 'help',
      title: 'Help',
      commands: [
        {
          id: 'help.shortcuts',
          label: 'Keyboard Shortcuts',
          accelerator: '?',
          enabled: true,
          run: a.showShortcuts,
        },
        { id: 'help.welcome', label: 'Welcome', enabled: true, run: a.showWelcome },
        { id: 'help.about', label: 'About Maleficium', enabled: true, run: a.showAbout },
      ],
    },
  ];
}
