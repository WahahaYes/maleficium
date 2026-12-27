// A complete ActionGroups whose every action is a mock, for tests of the
// command table and of the bindings built from it.

import { vi } from 'vitest';
import type { ActionGroups } from './actionGroups';
import { fileIn } from './projectFile';

export function fakeGroups(over: Partial<ActionGroups['active']> = {}) {
  const viewport = {
    openFind: vi.fn(),
    selectAll: vi.fn(),
    expandSelection: vi.fn(),
    shrinkSelection: vi.fn(),
  };
  const g = {
    app: { quit: vi.fn() },
    active: { path: fileIn('p', 'a.tex'), root: fileIn('p', ''), ...over },
    shell: {
      setPreset: vi.fn(),
      toggleTree: vi.fn(),
      togglePreview: vi.fn(),
      toggleLog: vi.fn(),
      toggleOutline: vi.fn(),
    },
    appearance: { setTheme: vi.fn(), setDensity: vi.fn() },
    project: {
      open: vi.fn(),
      openRoot: vi.fn(),
      openWelcome: vi.fn(),
      setRecentProjects: vi.fn(),
      findInProject: vi.fn(),
      undoReplace: vi.fn(),
    },
    files: {
      handleCreate: vi.fn(),
      handleDelete: vi.fn(),
      handleClean: vi.fn(),
      handleUndo: vi.fn(),
      closeBuffer: vi.fn(),
      save: vi.fn(),
      setMain: vi.fn(),
      resolveExternal: vi.fn(),
      openHistory: vi.fn(),
    },
    editor: {
      viewport: { current: viewport as typeof viewport | null },
      goToDefinition: vi.fn(),
      pickSection: vi.fn(),
      togglePick: vi.fn(),
    },
    compile: {
      compile: vi.fn(),
      cancel: vi.fn(() => Promise.resolve()),
      handleCompileFile: vi.fn(),
      openPrecheck: vi.fn(),
      autoCompile: true,
      setAutoCompile: vi.fn(),
      forwardSync: vi.fn(),
      zoom: vi.fn(),
    },
    texFiles: { remove: vi.fn() },
    exporter: {
      exportPdfAs: vi.fn(),
      exportZipAs: vi.fn(),
      exportBundleAs: vi.fn(),
      previewBundle: vi.fn(),
    },
    dialogs: { show: vi.fn(), palette: vi.fn(), template: vi.fn() },
  };
  return { g, viewport };
}
