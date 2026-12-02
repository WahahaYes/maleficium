import { describe, it, expect, vi, beforeEach } from 'vitest';

vi.mock('./events', () => ({ emit: vi.fn() }));
vi.mock('./compile', () => ({ cancelCompile: vi.fn(() => Promise.resolve()) }));

import { fakeGroups } from './actionGroups.fake';
import { commandActions, type ActionGroups } from './commandActions';
import type { CommandActions } from './commands';
import { emit } from './events';
import { cancelCompile } from './compile';

function groups(over: Partial<ActionGroups['active']> = {}) {
  const { g, viewport } = fakeGroups(over);
  return { g, viewport, a: commandActions(g) };
}

beforeEach(() => vi.clearAllMocks());

describe('commandActions', () => {
  it('routes every action to its group', () => {
    const { g, viewport, a } = groups();
    // [action, call it, the mock it must reach, expected args]
    const cases: [keyof CommandActions, () => void, unknown, unknown[]][] = [
      ['showWelcome', () => a.showWelcome(), g.project.openWelcome, []],
      ['findInProject', () => a.findInProject(), g.project.findInProject, []],
      ['undoReplace', () => a.undoReplace(), g.project.undoReplace, []],
      ['commandPalette', () => a.commandPalette(), g.dialogs.palette, ['>']],
      ['undoDelete', () => a.undoDelete(), g.files.handleUndo, []],
      ['showHistory', () => a.showHistory(), g.files.openHistory, []],
      ['renameActive', () => a.renameActive(), g.dialogs.show, ['rename']],
      ['deleteActive', () => a.deleteActive(), g.files.handleDelete, ['/p/a.tex']],
      ['findInFile', () => a.findInFile(), viewport.openFind, []],
      ['selectAll', () => a.selectAll(), viewport.selectAll, []],
      ['expandSelection', () => a.expandSelection(), viewport.expandSelection, []],
      ['shrinkSelection', () => a.shrinkSelection(), viewport.shrinkSelection, []],
      ['goToDefinition', () => a.goToDefinition(), g.editor.goToDefinition, []],
      ['goToLine', () => a.goToLine(), g.dialogs.show, ['goToLine']],
      ['pickOutlineSection', () => a.pickOutlineSection(7), g.editor.pickSection, [7]],
      ['toggleOutlinePick', () => a.toggleOutlinePick(7), g.editor.togglePick, [7]],
      ['setPreset', () => a.setPreset('editor'), g.shell.setPreset, ['editor']],
      ['toggleTree', () => a.toggleTree(), g.shell.toggleTree, []],
      ['togglePreview', () => a.togglePreview(), g.shell.togglePreview, []],
      ['toggleLog', () => a.toggleLog(), g.shell.toggleLog, []],
      ['toggleOutline', () => a.toggleOutline(), g.shell.toggleOutline, []],
      ['setTheme', () => a.setTheme('light'), g.appearance.setTheme, ['light']],
      ['setDensity', () => a.setDensity('compact'), g.appearance.setDensity, ['compact']],
      ['zoomPreview', () => a.zoomPreview('in'), g.compile.zoom, ['in']],
      ['showSettings', () => a.showSettings(), g.dialogs.show, ['settings']],
      ['showWidgets', () => a.showWidgets(), g.dialogs.widgets, []],
      ['compile', () => a.compile(), g.compile.compile, []],
      ['compileFile', () => a.compileFile(), g.compile.handleCompileFile, ['/p/a.tex']],
      ['makeOffline', () => a.makeOffline(), g.compile.makeOffline, []],
      ['showPrecheck', () => a.showPrecheck(), g.compile.openPrecheck, []],
      ['toggleAutoCompile', () => a.toggleAutoCompile(), g.compile.setAutoCompile, [false]],
      ['forwardSync', () => a.forwardSync(), g.compile.forwardSync, []],
      ['cancelCompile', () => a.cancelCompile(), cancelCompile, []],
      ['showShortcuts', () => a.showShortcuts(), g.dialogs.show, ['shortcuts']],
      ['showAbout', () => a.showAbout(), g.dialogs.show, ['about']],
    ];
    expect(new Set(cases.map((c) => c[0]))).toEqual(new Set(Object.keys(a)));
    for (const [name, run, mock, args] of cases) {
      vi.clearAllMocks();
      run();
      expect(mock, name).toHaveBeenCalledWith(...args);
    }
  });

  it('blocks Rename outside the project', () => {
    const { g, a } = groups({ root: null, inProject: false });
    a.renameActive();
    expect(g.dialogs.show).not.toHaveBeenCalled();
    expect(vi.mocked(emit).mock.calls.map(([e]) => e.event)).toEqual([
      { action: 'command.blocked', command: 'renameActive', reason: 'not-a-project-file' },
    ]);
  });

  it('Selection commands no-op before the editor mounts', () => {
    const { g } = groups();
    const a = commandActions({ ...g, editor: { ...g.editor, viewport: () => null } });
    expect(() => [a.selectAll(), a.findInFile()]).not.toThrow();
  });
});
