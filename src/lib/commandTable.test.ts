import { beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('./events', () => ({ emit: vi.fn(), emitFailure: vi.fn() }));
vi.mock('./recentProjects', () => ({ pruneRecentProjects: vi.fn() }));

import { fakeGroups } from './actionGroups.fake';
import { allRows, ROWS, type TableCommandId } from './commandTable';
import { buildMenus, runCommand, type MenuCommand, type MenuContext } from './commands';
import { emit, emitFailure } from './events';
import {
  chordCommand,
  chordLabel,
  containHeldKey,
  currentPlatform,
  gestures,
  shortcutRows,
} from './keymap';
import { pruneRecentProjects } from './recentProjects';

const ctx: MenuContext = {
  hasProject: true,
  hasDocument: true,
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
  outlineLines: [{ line: 7, title: 'Intro' }],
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
function run(id: TableCommandId, fake = fakeGroups(), label?: string) {
  const row = flat(buildMenus(ctx, () => fake.g).flatMap((s) => s.commands)).find(
    (c) => c.id === id && c.run && (label === undefined || c.label === label),
  );
  void row?.run?.();
  return fake;
}

/** An event whose target is inside the editor, or a text field. */
const inEditor = { closest: (sel: string) => (sel === '.cm-editor' ? {} : null) };
const inInput = { tagName: 'INPUT', closest: () => null };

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
      // The shortcuts list names a chorded command by a fixed label.
      if (r.chord) expect(typeof r.label, r.id).toBe('string');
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

  it('builds a menu section for every section a row names', () => {
    const titles = buildMenus(ctx, () => fakeGroups().g).map((s) => [s.id, s.title]);
    expect(titles).toEqual([
      ['file', 'File'],
      ['edit', 'Edit'],
      ['selection', 'Selection'],
      ['view', 'View'],
      ['tools', 'Tools'],
      ['help', 'Help'],
    ]);
    expect(new Set(ROWS.map((r) => r.section))).toEqual(new Set(titles.map(([id]) => id)));
  });

  it('runs each command against the app', () => {
    const cases: [TableCommandId, (f: ReturnType<typeof run>) => unknown, unknown[], string?][] = [
      ['file.open-project', ({ g }) => g.project.open, []],
      ['file.recent', ({ g }) => g.project.openRoot, ['/b/thesis'], 'thesis'],
      ['file.recent-clear', ({ g }) => g.project.setRecentProjects, [[]]],
      ['file.quick-open', ({ g }) => g.dialogs.palette, ['']],
      ['file.new-file', ({ g }) => g.files.handleCreate, ['/p', 'untitled.tex']],
      ['file.new-from-template', ({ g }) => g.dialogs.template, [true]],
      ['file.save', ({ g }) => g.files.save, []],
      ['file.close-file', ({ g }) => g.files.closeBuffer, ['/p/a.tex']],
      ['file.set-main', ({ g }) => g.files.setMain, ['/p/a.tex']],
      ['file.reload', ({ g }) => g.files.resolveExternal, ['reload']],
      ['file.keep-mine', ({ g }) => g.files.resolveExternal, ['keep']],
      ['file.export-pdf', ({ g }) => g.exporter.exportPdfAs, []],
      ['file.export-zip', ({ g }) => g.exporter.exportZipAs, []],
      ['file.export-bundle-folder', ({ g }) => g.exporter.exportBundleAs, ['folder']],
      ['file.export-bundle-single-file', ({ g }) => g.exporter.exportBundleAs, ['single-file']],
      ['file.preview-in-browser', ({ g }) => g.exporter.previewBundle, []],
      ['file.clean', ({ g }) => g.files.handleClean, []],
      ['edit.undo-delete', ({ g }) => g.files.handleUndo, []],
      ['edit.find', ({ viewport }) => viewport.openFind, []],
      ['search.find-in-project', ({ g }) => g.project.findInProject, []],
      ['search.undo-replace', ({ g }) => g.project.undoReplace, []],
      ['history.show', ({ g }) => g.files.openHistory, []],
      ['edit.rename', ({ g }) => g.dialogs.show, ['rename']],
      ['edit.delete', ({ g }) => g.files.handleDelete, ['/p/a.tex']],
      ['selection.select-all', ({ viewport }) => viewport.selectAll, []],
      ['selection.expand', ({ viewport }) => viewport.expandSelection, []],
      ['selection.shrink', ({ viewport }) => viewport.shrinkSelection, []],
      ['selection.go-to-line', ({ g }) => g.dialogs.show, ['goToLine']],
      ['selection.go-to-definition', ({ g }) => g.editor.goToDefinition, []],
      ['selection.pick-one', ({ g }) => g.editor.pickSection, [7]],
      ['selection.pick-many', ({ g }) => g.editor.togglePick, [7]],
      ['view.command-palette', ({ g }) => g.dialogs.palette, ['>']],
      ['view.preset-both', ({ g }) => g.shell.setPreset, ['both']],
      ['view.preset-editor', ({ g }) => g.shell.setPreset, ['editor']],
      ['view.preset-preview', ({ g }) => g.shell.setPreset, ['preview']],
      ['view.toggle-tree', ({ g }) => g.shell.toggleTree, []],
      ['view.toggle-preview', ({ g }) => g.shell.togglePreview, []],
      ['view.toggle-log', ({ g }) => g.shell.toggleLog, []],
      ['view.toggle-outline', ({ g }) => g.shell.toggleOutline, []],
      ['view.zoom-in', ({ g }) => g.compile.zoom, ['in']],
      ['view.zoom-out', ({ g }) => g.compile.zoom, ['out']],
      ['view.zoom-fit-width', ({ g }) => g.compile.zoom, ['fit-width']],
      ['view.zoom-fit-page', ({ g }) => g.compile.zoom, ['fit-page']],
      ['view.theme-dark', ({ g }) => g.appearance.setTheme, ['dark']],
      ['view.theme-light', ({ g }) => g.appearance.setTheme, ['light']],
      ['view.density-comfortable', ({ g }) => g.appearance.setDensity, ['comfortable']],
      ['view.density-compact', ({ g }) => g.appearance.setDensity, ['compact']],
      ['appearance.settings', ({ g }) => g.dialogs.show, ['settings']],
      ['tools.compile', ({ g }) => g.compile.compile, []],
      ['tools.compile-file', ({ g }) => g.compile.handleCompileFile, ['/p/a.tex']],
      ['tools.cancel', ({ g }) => g.compile.cancel, []],
      ['tools.auto-compile', ({ g }) => g.compile.setAutoCompile, [false]],
      ['tools.precheck-warnings', ({ g }) => g.compile.openPrecheck, []],
      ['tools.forward-sync', ({ g }) => g.compile.forwardSync, []],
      ['help.shortcuts', ({ g }) => g.dialogs.show, ['shortcuts']],
      ['help.welcome', ({ g }) => g.project.openWelcome, []],
      ['help.about', ({ g }) => g.dialogs.show, ['about']],
    ];
    // Every runnable row is covered.
    const runnable = allRows()
      .filter((r) => r.run || r.items)
      .map((r) => r.id);
    expect(new Set(cases.map((c) => c[0]))).toEqual(new Set(runnable));
    for (const [id, mock, args, label] of cases) {
      vi.clearAllMocks();
      const fake = run(id, undefined, label);
      expect(mock(fake), id).toHaveBeenCalledWith(...args);
    }
  });

  it('clears the stored recents with the list', () => {
    run('file.recent-clear');
    expect(pruneRecentProjects).toHaveBeenCalledOnce();
  });

  it('blocks New File without a project', () => {
    const { g } = run('file.new-file', fakeGroups({ root: null, inProject: false }));
    expect(g.files.handleCreate).not.toHaveBeenCalled();
    expect(vi.mocked(emit).mock.calls.map(([e]) => e.event)).toEqual([
      { action: 'command.blocked', command: 'newFile', reason: 'no-project' },
    ]);
  });

  it('blocks Rename outside the project', () => {
    const { g } = run('edit.rename', fakeGroups({ root: null, inProject: false }));
    expect(g.dialogs.show).not.toHaveBeenCalled();
    expect(vi.mocked(emit).mock.calls.map(([e]) => e.event)).toEqual([
      { action: 'command.blocked', command: 'renameActive', reason: 'not-a-project-file' },
    ]);
  });

  it('Selection commands no-op before the editor mounts', () => {
    const { g, viewport } = fakeGroups();
    const fake = { g: { ...g, editor: { ...g.editor, viewport: { current: null } } }, viewport };
    expect(() => {
      for (const id of ['edit.find', 'selection.select-all'] as const) run(id, fake);
    }).not.toThrow();
  });

  it('reports a Cancel Compile that fails', async () => {
    const failure = new Error('gone');
    const fake = fakeGroups();
    vi.mocked(fake.g.compile.cancel).mockRejectedValueOnce(failure);
    run('tools.cancel', fake);
    await vi.waitFor(() => expect(emitFailure).toHaveBeenCalledOnce());
    expect(vi.mocked(emitFailure).mock.calls[0]).toEqual([
      'compile',
      'user',
      'cancel failed',
      failure,
      { action: 'compile.cancel-failed' },
    ]);
  });

  it('hides Reload and Keep Mine until a file changed on disk', () => {
    const visible = (reloadPending: boolean) =>
      buildMenus({ ...ctx, reloadPending }, () => fakeGroups().g)
        .find((s) => s.id === 'file')!
        .commands.filter((c) => c.visible !== false)
        .map((c) => c.id);
    expect(visible(true)).toEqual(expect.arrayContaining(['file.reload', 'file.keep-mine']));
    expect(visible(false)).not.toEqual(expect.arrayContaining(['file.reload']));
    expect(visible(false)).not.toEqual(expect.arrayContaining(['file.keep-mine']));
  });
});

describe('runCommand', () => {
  it('runs an enabled, visible command and nothing else', () => {
    const { g } = fakeGroups();
    runCommand('tools.compile', ctx, g);
    expect(g.compile.compile).toHaveBeenCalledOnce();
    // Disabled while compiling.
    runCommand('tools.compile', { ...ctx, compiling: true }, g);
    // Hidden until a file changed on disk.
    runCommand('file.reload', { ...ctx, reloadPending: false }, g);
    runCommand('file.reload', ctx, g);
    // Not a command; a submenu parent with nothing to run.
    runCommand('tools.nothing', ctx, g);
    runCommand('view.zoom', ctx, g);
    expect(g.compile.compile).toHaveBeenCalledOnce();
    expect(g.files.resolveExternal.mock.calls).toEqual([['reload']]);
  });
});

describe('chords from the table', () => {
  it('maps a key event to its command', () => {
    expect(chordCommand(key({ key: 'o', ctrlKey: true }))).toBe('file.open-project');
    expect(chordCommand(key({ key: 'O', metaKey: true }))).toBe('file.open-project');
    expect(chordCommand(key({ key: 's', ctrlKey: true }))).toBe('file.save');
    expect(chordCommand(key({ key: 'w', ctrlKey: true }))).toBe('file.close-file');
    expect(chordCommand(key({ key: 'p', ctrlKey: true }))).toBe('file.quick-open');
    expect(chordCommand(key({ key: 'r', ctrlKey: true }))).toBe('tools.compile');
    expect(chordCommand(key({ key: 'b', ctrlKey: true }))).toBe('view.toggle-tree');
    expect(chordCommand(key({ key: 'g', ctrlKey: true }))).toBe('selection.go-to-line');
    expect(chordCommand(key({ key: 'h', ctrlKey: true }))).toBe('history.show');
    expect(chordCommand(key({ key: 'P', ctrlKey: true, shiftKey: true }))).toBe(
      'view.command-palette',
    );
    expect(chordCommand(key({ key: 'F', ctrlKey: true, shiftKey: true }))).toBe(
      'search.find-in-project',
    );
    expect(chordCommand(key({ key: 'j', ctrlKey: true, altKey: true }))).toBe('tools.forward-sync');
    expect(chordCommand(key({ key: 'F12' }))).toBe('selection.go-to-definition');
    expect(chordCommand(key({ key: '0', ctrlKey: true }))).toBe('view.zoom-fit-width');
    expect(chordCommand(key({ key: '-', ctrlKey: true }))).toBe('view.zoom-out');
    expect(chordCommand(key({ key: '_', ctrlKey: true, shiftKey: true }))).toBe('view.zoom-out');
  });

  it('zooms in on = and on +', () => {
    expect(chordCommand(key({ key: '=', ctrlKey: true }))).toBe('view.zoom-in');
    expect(chordCommand(key({ key: '+', ctrlKey: true, shiftKey: true }))).toBe('view.zoom-in');
    expect(chordCommand(key({ key: '0', ctrlKey: true, shiftKey: true }))).toBeNull();
  });

  it('leaves bare and Alt-modified keys alone', () => {
    expect(chordCommand(key({ key: '=' }))).toBeNull();
    expect(chordCommand(key({ key: '-', ctrlKey: true, altKey: true }))).toBeNull();
    expect(chordCommand(key({ key: 'j' }))).toBeNull();
    expect(chordCommand(key({ key: 'F', ctrlKey: true, altKey: true }))).toBeNull();
  });

  it('keeps Ctrl+R to compile and Ctrl+Alt+J to forward sync', () => {
    expect(chordCommand(key({ key: 'r', ctrlKey: true, shiftKey: true }))).toBeNull();
    expect(chordCommand(key({ key: 'r', metaKey: true }))).toBe('tools.compile');
    expect(chordCommand(key({ key: 'j', ctrlKey: true, altKey: true, shiftKey: true }))).toBeNull();
    expect(chordCommand(key({ key: 'j', ctrlKey: true }))).toBeNull();
  });

  it('claims Ctrl+A outside the editor and text fields only', () => {
    const select = (target: object | null) =>
      chordCommand(key({ key: 'a', ctrlKey: true, target: target as EventTarget | null }));
    expect(select(inInput)).toBeNull();
    expect(select(inEditor)).toBeNull();
    expect(select({ tagName: 'BODY', closest: () => null })).toBe('selection.select-all');
  });

  it('leaves Ctrl+F to the editor inside it', () => {
    const find = (target: object | null) =>
      chordCommand(key({ key: 'f', ctrlKey: true, target: target as EventTarget | null }));
    expect(find(inEditor)).toBeNull();
    expect(find(inInput)).toBe('edit.find');
    expect(find(null)).toBe('edit.find');
  });

  it('steps the selection with Shift+Alt+Arrow inside the editor only', () => {
    const step = (k: string, target: object | null, extra: Partial<KeyboardEvent> = {}) =>
      chordCommand(
        key({
          key: k,
          shiftKey: true,
          altKey: true,
          target: target as EventTarget | null,
          ...extra,
        }),
      );
    expect(step('ArrowRight', inEditor)).toBe('selection.expand');
    expect(step('ArrowLeft', inEditor)).toBe('selection.shrink');
    expect(step('ArrowRight', null)).toBeNull();
    expect(step('ArrowRight', inEditor, { ctrlKey: true })).toBeNull();
  });

  it('opens the shortcuts list on ? outside text fields', () => {
    const q = (target: object | null) =>
      chordCommand(key({ key: '?', shiftKey: true, target: target as EventTarget | null }));
    expect(q(null)).toBe('help.shortcuts');
    expect(q({ tagName: 'DIV', closest: () => null })).toBe('help.shortcuts');
    expect(q(inInput)).toBeNull();
    expect(q({ tagName: 'TEXTAREA', closest: () => null })).toBeNull();
    expect(q({ tagName: 'DIV', isContentEditable: true, closest: () => null })).toBeNull();
    expect(q(inEditor)).toBeNull();
    expect(chordCommand(key({ key: '?', ctrlKey: true, shiftKey: true }))).toBeNull();
  });

  it('matches modifiers exactly', () => {
    expect(chordCommand(key({ key: 'o' }))).toBeNull();
    expect(chordCommand(key({ key: 'o', ctrlKey: true, shiftKey: true }))).toBeNull();
    expect(chordCommand(key({ key: 'o', ctrlKey: true, altKey: true }))).toBeNull();
    // Ctrl+Shift+P is the command palette, not Go to File.
    expect(chordCommand(key({ key: 'P', ctrlKey: true, shiftKey: true }))).toBe(
      'view.command-palette',
    );
    expect(chordCommand(key({ key: 'x', ctrlKey: true }))).toBeNull();
  });

  it('labels a chord the way menus show it', () => {
    expect(chordLabel({ key: 'o', mod: true })).toBe('Ctrl+O');
    expect(chordLabel({ key: 'p', mod: true, shift: true })).toBe('Ctrl+Shift+P');
    expect(chordLabel({ key: 'j', mod: true, alt: true })).toBe('Ctrl+Alt+J');
    expect(chordLabel({ key: 'F12' })).toBe('F12');
    expect(chordLabel({ key: 'ArrowRight', shift: true, alt: true })).toBe('Shift+Alt+Right');
    expect(chordLabel({ key: '=', mod: true })).toBe('Ctrl+=');
    expect(chordLabel({ key: '?', shift: 'any' })).toBe('?');
  });

  it('labels a chord with Apple symbols on a Mac', () => {
    expect(chordLabel({ key: 'o', mod: true }, 'mac')).toBe('⌘O');
    expect(chordLabel({ key: 'p', mod: true, shift: true }, 'mac')).toBe('⇧⌘P');
    expect(chordLabel({ key: 'j', mod: true, alt: true }, 'mac')).toBe('⌥⌘J');
    expect(chordLabel({ key: 'F12' }, 'mac')).toBe('F12');
    expect(chordLabel({ key: 'ArrowRight', shift: true, alt: true }, 'mac')).toBe('⌥⇧→');
    expect(chordLabel({ key: 'ArrowLeft', shift: true, alt: true }, 'mac')).toBe('⌥⇧←');
    expect(chordLabel({ key: '=', mod: true }, 'mac')).toBe('⌘=');
    expect(chordLabel({ key: '?', shift: 'any' }, 'mac')).toBe('?');
  });

  it('reads the platform as other without a navigator', () => {
    expect(currentPlatform()).toBe('other');
    const accelerators = buildMenus(ctx, () => fakeGroups().g)
      .flatMap((s) => flat(s.commands))
      .filter((c) => c.accelerator)
      .map((c) => [c.id, c.accelerator]);
    expect(accelerators).toEqual([
      ['file.open-project', 'Ctrl+O'],
      ['file.quick-open', 'Ctrl+P'],
      ['file.save', 'Ctrl+S'],
      ['file.close-file', 'Ctrl+W'],
      ['edit.find', 'Ctrl+F'],
      ['search.find-in-project', 'Ctrl+Shift+F'],
      ['history.show', 'Ctrl+H'],
      ['selection.select-all', 'Ctrl+A'],
      ['selection.expand', 'Shift+Alt+Right'],
      ['selection.shrink', 'Shift+Alt+Left'],
      ['selection.go-to-line', 'Ctrl+G'],
      ['selection.go-to-definition', 'F12'],
      ['view.command-palette', 'Ctrl+Shift+P'],
      ['view.toggle-tree', 'Ctrl+B'],
      ['view.zoom-in', 'Ctrl+='],
      ['view.zoom-out', 'Ctrl+-'],
      ['view.zoom-fit-width', 'Ctrl+0'],
      ['tools.compile', 'Ctrl+R'],
      ['tools.forward-sync', 'Ctrl+Alt+J'],
      ['help.shortcuts', '?'],
    ]);
  });
});

describe('containHeldKey', () => {
  it('drops the repeats of a key that a dialog opened or closed under', () => {
    const contain = containHeldKey();
    const modal = {};
    const reaches = (inside: unknown, repeat: boolean) => {
      const stop = vi.fn();
      const target = { closest: () => inside };
      contain({ target, repeat, preventDefault: stop, stopPropagation: stop } as never);
      return stop.mock.calls.length === 0;
    };
    expect(reaches(modal, false)).toBe(true);
    expect(reaches(modal, true)).toBe(true);
    expect(reaches(null, true)).toBe(false);
    expect(reaches({}, true)).toBe(false);
    // A new press counts at once, whether or not the last one's release arrived.
    expect(reaches(null, false)).toBe(true);
    expect(reaches(null, true)).toBe(true);
    expect(reaches(modal, true)).toBe(false);
  });
});

describe('shortcut rows', () => {
  const rows = shortcutRows();

  it('names each chorded command once by its menu path, then the gestures', () => {
    const chorded = allRows().filter((r) => r.chord);
    expect(rows.slice(0, chorded.length).map((r) => r.keys)).toEqual(
      chorded.map((r) => (r.chord ? chordLabel(r.chord) : '')),
    );
    expect(rows.slice(chorded.length)).toEqual(gestures('other'));
    expect(rows.map((r) => r.label)).toEqual(
      expect.arrayContaining([
        'File › Open Project…',
        'View › Zoom › Zoom In',
        'Selection › Expand Selection',
        'Tools › Compile',
        'Help › Keyboard Shortcuts',
      ]),
    );
    expect(new Set(rows.map((r) => r.label)).size).toBe(rows.length);
    expect(rows.find((r) => r.label === 'View › Zoom › Zoom In')?.keys).toBe('Ctrl+=');
    expect(rows.find((r) => r.label === 'Selection › Expand Selection')?.keys).toBe(
      'Shift+Alt+Right',
    );
  });

  it('spells the keys with Apple symbols on a Mac', () => {
    const mac = shortcutRows('mac');
    expect(mac.map((r) => r.label)).toEqual(rows.map((r) => r.label));
    expect(mac.find((r) => r.label === 'View › Zoom › Zoom In')?.keys).toBe('⌘=');
    expect(mac.find((r) => r.label === 'Selection › Expand Selection')?.keys).toBe('⌥⇧→');
    expect(mac.find((r) => r.label === 'Tools › Compile')?.keys).toBe('⌘R');
    expect(rows.find((r) => r.label === 'Tools › Compile')?.keys).toBe('Ctrl+R');
    const keysOf = (rs: typeof rows, label: string) => rs.find((r) => r.label === label)?.keys;
    expect(keysOf(mac, 'Next open file')).toBe('⌃Tab');
    expect(keysOf(mac, 'Previous open file')).toBe('⌃⇧Tab');
    expect(keysOf(mac, 'Go to Definition')).toBe('⌘click');
    expect(keysOf(rows, 'Next open file')).toBe('Ctrl+Tab');
    expect(keysOf(mac, 'SyncTeX: PDF → editor')).toBe('Click the PDF');
    expect(keysOf(mac, 'Resize panes (splitter focused)')).toBe('← / →');
  });

  it('matches the menus: every accelerator is listed against its menu path', () => {
    const listed = new Map(rows.map((r) => [r.label, r.keys]));
    const paths: [string, string][] = [];
    const walk = (cmds: MenuCommand[], path: string) => {
      for (const c of cmds) {
        const label = `${path} › ${c.label}`;
        if (c.accelerator) paths.push([label, c.accelerator]);
        walk(c.children ?? [], label);
      }
    };
    for (const s of buildMenus(ctx, () => fakeGroups().g)) walk(s.commands, s.title);
    expect(paths.length).toBeGreaterThan(0);
    for (const [label, keys] of paths) expect(listed.get(label), label).toBe(keys);
  });
});
