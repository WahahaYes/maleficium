import { describe, it, expect } from 'vitest';
import { fakeGroups } from './actionGroups.fake';
import { buildMenus, type MenuContext } from './commands';

const baseCtx: MenuContext = {
  hasProject: true,
  hasDocument: true,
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
  outlineLines: [{ line: 3, title: 'Intro' }],
  outlinePicks: [3],
  undoDelete: 'ch/a.tex',
  canUndoReplace: false,
  reloadPending: false,
  theme: 'dark',
  density: 'comfortable',
  recentProjects: [],
};
/** The menus over mock action groups. */
const menus = (ctx: MenuContext, g = fakeGroups().g) => buildMenus(ctx, () => g);

describe('command registry', () => {
  it('no dead placeholder rows survive (every visible row is real)', () => {
    // Context-gated rows (Cancel while idle, Reload with nothing pending,
    // Open Recent with no recents) are honest state, not placeholders: they
    // run when their context holds. This pin only forbids PERMANENTLY dead
    // rows (no run in ANY context, `soon` label).
    const cmds = menus(baseCtx).flatMap((s) => s.commands);
    for (const c of cmds) {
      expect(c.label, c.id).not.toMatch(/soon/i);
      expect((c as { soon?: boolean }).soon ?? false, c.id).toBe(false);
      if (
        c.visible !== false &&
        (!c.children || c.children.length === 0) &&
        c.id !== 'file.recent'
      ) {
        expect(typeof c.run, c.id).toBe('function');
      }
      for (const k of c.children ?? []) {
        expect(typeof k.run, `${c.id}>${k.id}`).toBe('function');
      }
    }
    // ...and every gated row enables in SOME context (no always-disabled).
    const gated: [MenuContext, string][] = [
      [{ ...baseCtx, compiling: true }, 'tools.cancel'],
      [{ ...baseCtx, reloadPending: true }, 'file.reload'],
      [{ ...baseCtx, reloadPending: true }, 'file.keep-mine'],
      [{ ...baseCtx, recentProjects: ['/a/paper'] }, 'file.recent'],
    ];
    for (const [ctx, id] of gated) {
      const found = menus(ctx)
        .flatMap((s) => s.commands)
        .find((c) => c.id === id)!;
      expect(found.enabled, id).toBe(true);
      const runs = (found.children ?? [found]).map((k) => typeof k.run);
      expect(
        runs.every((t) => t === 'function'),
        id,
      ).toBe(true);
    }
  });
  it('recent projects submenu lists recents, disabled when empty', () => {
    const all = menus(baseCtx).flatMap((s) => s.commands);
    expect(all.find((c) => c.id === 'file.recent')!.enabled).toBe(false);
    const withRecents = menus({ ...baseCtx, recentProjects: ['/b/thesis', '/a/paper'] })
      .flatMap((s) => s.commands)
      .find((c) => c.id === 'file.recent')!;
    expect(withRecents.enabled).toBe(true);
    expect(withRecents.children?.map((k) => k.label)).toEqual(['thesis', 'paper', 'Clear Recents']);
    expect(withRecents.children?.[withRecents.children.length - 1]?.id).toBe('file.recent-clear');
    for (const k of withRecents.children ?? []) {
      expect(typeof k.run, k.label).toBe('function');
    }
  });
  it('outline submenu caps stay deliberate (25) and labeled honest', () => {
    // Submenu rows cap at PICK_CAP with the full outline one click away in
    // the tree column. 101 sections → 25 rows, no silent truncation.
    const lines = Array.from({ length: 101 }, (_, i) => ({ line: i + 1, title: `S${i + 1}` }));
    const all = menus({ ...baseCtx, outlineLines: lines }).flatMap((s) => s.commands);
    expect(all.find((c) => c.id === 'selection.pick-one')!.children?.length).toBe(25);
    expect(all.find((c) => c.id === 'selection.pick-many')!.children?.length).toBe(25);
  });
  it('pick-many marks picked sections and counts them in its label', () => {
    const lines = [
      { line: 3, title: 'Intro' },
      { line: 9, title: 'Method' },
    ];
    const find = (outlinePicks: number[]) =>
      menus({ ...baseCtx, outlineLines: lines, outlinePicks })
        .flatMap((s) => s.commands)
        .find((c) => c.id === 'selection.pick-many')!;
    const picked = find([9]);
    expect(picked.label).toBe('Pick Sections (1)…');
    expect(picked.children?.map((k) => [k.label, k.checked])).toEqual([
      ['3: Intro', false],
      ['✓ 9: Method', true],
    ]);
    const none = find([]);
    expect(none.label).toBe('Pick Sections…');
    expect(none.children?.map((k) => [k.label, k.checked])).toEqual([
      ['3: Intro', undefined],
      ['9: Method', undefined],
    ]);
  });
  it('disabled states match context (compiling / no-project / trash-empty)', () => {
    const find = (ctx: MenuContext, id: string) =>
      menus(ctx)
        .flatMap((s) => s.commands)
        .find((c) => c.id === id)!;
    expect(find({ ...baseCtx, compiling: true }, 'tools.compile').enabled).toBe(false);
    expect(find({ ...baseCtx, compiling: true }, 'tools.cancel').enabled).toBe(true);
    expect(find({ ...baseCtx, hasProject: false }, 'file.new-file').enabled).toBe(false);
    expect(find({ ...baseCtx, hasDocument: false }, 'file.close-file').enabled).toBe(false);
    expect(find(baseCtx, 'edit.undo-delete')).toMatchObject({
      label: 'Undo Delete of ch/a.tex',
      enabled: true,
    });
    expect(find({ ...baseCtx, undoDelete: null }, 'edit.undo-delete')).toMatchObject({
      label: 'Undo Delete',
      enabled: false,
    });
    expect(find({ ...baseCtx, reloadPending: true }, 'file.reload').visible).toBe(true);
    expect(find(baseCtx, 'file.reload').visible).toBe(false);
    for (const id of ['history.show', 'file.set-main']) {
      expect(find({ ...baseCtx, hasDocument: false }, id).enabled, id).toBe(false);
    }
    for (const id of [
      'file.preview-in-browser',
      'file.export-pdf',
      'file.export-bundle',
      'view.zoom',
    ]) {
      expect(find(baseCtx, id).enabled, id).toBe(true);
      const closed = find({ ...baseCtx, pdfOpen: false }, id);
      expect(
        [closed, ...(closed.children ?? [])].some((c) => c.enabled),
        id,
      ).toBe(false);
    }
  });
});
