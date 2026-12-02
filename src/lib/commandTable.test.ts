import { beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('./events', () => ({ emit: vi.fn() }));
vi.mock('./recentProjects', () => ({ pruneRecentProjects: vi.fn() }));

import { fakeGroups } from './actionGroups.fake';
import { allRows, ROWS, type TableCommandId } from './commandTable';
import { buildMenus, type MenuCommand, type MenuContext } from './commands';
import { emit } from './events';
import { chordCommand, chordLabel } from './keymap';
import { pruneRecentProjects } from './recentProjects';

const ctx: MenuContext = {
  hasProject: true,
  isProjectFile: true,
  dirty: false,
  compiling: false,
  autoCompile: true,
  precheckCount: 0,
  pdfOpen: true,
  editorReady: true,
  view: { tree: true, editor: true, preview: true },
  preset: 'both',
  logCollapsed: false,
  outlineVisible: true,
  outlineLines: [],
  outlinePicks: [],
  canUndoDelete: false,
  canUndoReplace: false,
  historyAvailable: true,
  reloadPending: true,
  theme: 'dark',
  density: 'comfortable',
  recentProjects: ['/b/thesis'],
};

function flat(cmds: MenuCommand[]): MenuCommand[] {
  return cmds.flatMap((c) => [c, ...flat(c.children ?? [])]);
}

/** Run the menu row for `id`, as a click on it would. */
function run(id: TableCommandId, g = fakeGroups().g, label?: string) {
  const row = flat(buildMenus(ctx, g).flatMap((s) => s.commands)).find(
    (c) => c.id === id && c.run && (label === undefined || c.label === label),
  );
  void row?.run?.();
  return g;
}

function key(init: Partial<KeyboardEvent> & { key: string }): KeyboardEvent {
  return {
    ctrlKey: false,
    metaKey: false,
    shiftKey: false,
    altKey: false,
    target: null,
    ...init,
  } as KeyboardEvent;
}

beforeEach(() => vi.clearAllMocks());

describe('command table', () => {
  it('declares each command once, in whole groups, with something to do', () => {
    const rows = allRows();
    const ids = rows.map((r) => r.id);
    expect(new Set(ids).size).toBe(ids.length);
    for (const r of rows) {
      expect(r.run ?? r.children ?? r.items, r.id).toBeDefined();
    }
    // A group's rows are adjacent, so a divider between groups never splits one.
    const groups = ROWS.map((r) => `${r.section}/${r.group}`);
    const runs = groups.filter((g, i) => g !== groups[i - 1]);
    expect(new Set(runs).size).toBe(runs.length);
  });

  it('gives no two commands the same chord in one scope', () => {
    const chords = allRows().flatMap((r) =>
      r.chord
        ? [r.chord.key, ...(r.chord.also ?? [])].map((k) =>
            [
              k.toLowerCase(),
              r.chord?.mod ?? false,
              r.chord?.alt ?? false,
              r.chord?.shift ?? false,
              r.chord?.scope ?? 'global',
            ].join(' '),
          )
        : [],
    );
    expect(new Set(chords).size).toBe(chords.length);
  });

  it('runs each File command against the app', () => {
    const cases: [TableCommandId, (g: ReturnType<typeof run>) => unknown, unknown[], string?][] = [
      ['file.open-project', (g) => g.project.open, []],
      ['file.recent', (g) => g.project.openRoot, ['/b/thesis'], 'thesis'],
      ['file.recent-clear', (g) => g.project.setRecentProjects, [[]]],
      ['file.quick-open', (g) => g.dialogs.palette, ['']],
      ['file.new-file', (g) => g.files.handleCreate, ['/p', 'untitled.tex']],
      ['file.new-from-template', (g) => g.dialogs.template, ['gallery']],
      ['file.save-as-template', (g) => g.dialogs.template, ['save']],
      ['file.import-template', (g) => g.dialogs.template, ['import']],
      ['file.save', (g) => g.files.save, []],
      ['file.close-file', (g) => g.files.closeBuffer, ['/p/a.tex']],
      ['file.set-main', (g) => g.files.setMain, ['/p/a.tex']],
      ['file.reload', (g) => g.files.resolveExternal, ['reload']],
      ['file.keep-mine', (g) => g.files.resolveExternal, ['keep']],
      ['file.export-pdf', (g) => g.exporter.exportPdfAs, []],
      ['file.export-zip', (g) => g.exporter.exportZipAs, []],
      ['file.export-bundle-folder', (g) => g.exporter.exportBundleAs, ['folder']],
      ['file.export-bundle-single-file', (g) => g.exporter.exportBundleAs, ['single-file']],
      ['file.preview-in-browser', (g) => g.exporter.previewBundle, []],
      ['file.clean', (g) => g.files.handleClean, []],
    ];
    // Every runnable File row is covered.
    const runnable = allRows()
      .filter((r) => r.section === 'file' && (r.run || r.items))
      .map((r) => r.id);
    expect(new Set(cases.map((c) => c[0]))).toEqual(new Set(runnable));
    for (const [id, mock, args, label] of cases) {
      const g = run(id, undefined, label);
      expect(mock(g), id).toHaveBeenCalledWith(...args);
    }
  });

  it('clears the stored recents with the list', () => {
    run('file.recent-clear');
    expect(pruneRecentProjects).toHaveBeenCalledOnce();
  });

  it('blocks New File without a project', () => {
    const g = run('file.new-file', fakeGroups({ root: null, inProject: false }).g);
    expect(g.files.handleCreate).not.toHaveBeenCalled();
    expect(vi.mocked(emit).mock.calls.map(([e]) => e.event)).toEqual([
      { action: 'command.blocked', command: 'newFile', reason: 'no-project' },
    ]);
  });

  it('hides Reload and Keep Mine until a file changed on disk', () => {
    const visible = (reloadPending: boolean) =>
      buildMenus({ ...ctx, reloadPending }, fakeGroups().g)
        .find((s) => s.id === 'file')!
        .commands.filter((c) => c.visible !== false)
        .map((c) => c.id);
    expect(visible(true)).toEqual(expect.arrayContaining(['file.reload', 'file.keep-mine']));
    expect(visible(false)).not.toEqual(expect.arrayContaining(['file.reload']));
    expect(visible(false)).not.toEqual(expect.arrayContaining(['file.keep-mine']));
  });
});

describe('chords from the table', () => {
  it('maps a key event to its command', () => {
    expect(chordCommand(key({ key: 'o', ctrlKey: true }))).toBe('file.open-project');
    expect(chordCommand(key({ key: 'O', metaKey: true }))).toBe('file.open-project');
    expect(chordCommand(key({ key: 's', ctrlKey: true }))).toBe('file.save');
    expect(chordCommand(key({ key: 'w', ctrlKey: true }))).toBe('file.close-file');
    expect(chordCommand(key({ key: 'p', ctrlKey: true }))).toBe('file.quick-open');
  });

  it('matches modifiers exactly', () => {
    expect(chordCommand(key({ key: 'o' }))).toBeNull();
    expect(chordCommand(key({ key: 'o', ctrlKey: true, shiftKey: true }))).toBeNull();
    expect(chordCommand(key({ key: 'o', ctrlKey: true, altKey: true }))).toBeNull();
    // Ctrl+Shift+P is the command palette, not Go to File.
    expect(chordCommand(key({ key: 'P', ctrlKey: true, shiftKey: true }))).toBeNull();
    expect(chordCommand(key({ key: 'x', ctrlKey: true }))).toBeNull();
  });

  it('labels a chord the way menus show it', () => {
    expect(chordLabel({ key: 'o', mod: true })).toBe('Ctrl+O');
    expect(chordLabel({ key: 'p', mod: true, shift: true })).toBe('Ctrl+Shift+P');
    expect(chordLabel({ key: 'j', mod: true, alt: true })).toBe('Ctrl+Alt+J');
    expect(chordLabel({ key: 'F12' })).toBe('F12');
    const accelerators = buildMenus(ctx, fakeGroups().g)
      .find((s) => s.id === 'file')!
      .commands.filter((c) => c.accelerator)
      .map((c) => [c.id, c.accelerator]);
    expect(accelerators).toEqual([
      ['file.open-project', 'Ctrl+O'],
      ['file.quick-open', 'Ctrl+P'],
      ['file.save', 'Ctrl+S'],
      ['file.close-file', 'Ctrl+W'],
    ]);
  });
});
