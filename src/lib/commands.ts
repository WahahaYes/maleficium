// commands.ts — the menus, built from the command table (commandTable.ts),
// and `runCommand`, which runs one command by id. Menus, buttons, chords and
// tools invoke these entries; no handler lives only inside a component. Ids
// are `domain.verb-noun`; labels are Title Case (`…` iff dialog); destructive
// commands confirm via dialog; every visible row runs.

import type { ActionGroups } from './actionGroups';
import {
  allRows,
  ROWS,
  SECTIONS,
  type SectionId,
  type TableCommandId,
  type TableRow,
} from './commandTable';
import { chordLabel } from './keymap';

/** The id of every command, submenu rows included. */
export type CommandId = TableCommandId;

export type ViewPreset = 'both' | 'editor' | 'preview' | 'custom';
export type ViewState = { tree: boolean; editor: boolean; preview: boolean };

export function presetOf(v: ViewState): ViewPreset {
  if (v.tree && v.editor && v.preview) return 'both';
  if (!v.tree && v.editor && !v.preview) return 'editor';
  if (!v.tree && !v.editor && v.preview) return 'preview';
  return 'custom';
}

import type { Density } from './theme';

export interface MenuContext {
  hasProject: boolean;
  /** A document is open (text, preview or large-file placeholder). */
  hasDocument: boolean;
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
  /** The project-relative file that Undo Delete restores, or null. */
  undoDelete: string | null;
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

/** One menu row, with its submenu, from its row in the command table. */
function menuCommand(row: TableRow, ctx: MenuContext, g: () => ActionGroups): MenuCommand {
  const run = row.run;
  const children = [
    ...(row.items?.(ctx) ?? []).map((item): MenuCommand => ({
      id: row.id,
      label: item.label,
      checked: item.checked,
      enabled: true,
      run: () => void item.run(g()),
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
    run: run && (() => void run(g())),
  };
}

/** One menu section built from the table's rows for it. */
function tableSection(
  id: SectionId,
  title: string,
  ctx: MenuContext,
  g: () => ActionGroups,
): MenuSection {
  return {
    id,
    title,
    commands: ROWS.filter((row) => row.section === id).map((row) => menuCommand(row, ctx, g)),
  };
}

/** The menus for `ctx`; each command looks up its actions through `g` when it runs. */
export function buildMenus(ctx: MenuContext, g: () => ActionGroups): MenuSection[] {
  return SECTIONS.map(([id, title]) => tableSection(id, title, ctx, g));
}

/**
 * Runs the command with this id, if its row is enabled and visible for `ctx`.
 * Disabled, hidden, unknown and run-less rows do nothing.
 */
export function runCommand(id: string, ctx: MenuContext, g: ActionGroups): void {
  const row = allRows().find((r) => r.id === id);
  if (!row?.run) return;
  if (!(row.enabled?.(ctx) ?? true) || !(row.visible?.(ctx) ?? true)) return;
  void row.run(g);
}
