import { describe, expect, it, vi } from 'vitest';
import type { ApprovalRequired, WidgetApprovalStatus, WidgetsStatus } from './generated/api';
import { createRuntimeModel, runtimeEventFor, type WidgetsIo } from './widgetApproval';
import type { BusEvent } from './generated/events';
import { buildRuntimeRow, buildRuntimeRows, runtimeUnavailable } from './widgets.view';

const NO = { connectDomains: [], resourceDomains: [], frameDomains: [] };
const INFO = {
  reference: 'stl-viewer@1',
  version: '1.2.0',
  title: 'STL viewer',
  description: 'Orbits meshes',
  authors: ['Example'],
  license: 'MIT',
  vendored: [{ name: 'three', version: '0.186.1', license: 'MIT' }],
  webgl: true,
  players: [],
  widgets: ['fig-part'],
  warnings: [],
};

const RUNTIME_REQ = (over: Partial<ApprovalRequired> = {}) =>
  ({
    status: 'approval_required',
    widget: 'fig-part',
    path: 'runtimes/stl-viewer@1',
    digest: 'e'.repeat(64),
    cause: 'never_approved',
    declaredOrigins: NO,
    autoApprove: false,
    panel: 'View > Widgets',
    whatHappens: '',
    userAction: '',
    agentMustNot: [],
    message: '',
    runtime: { ...INFO },
    ...over,
  }) as WidgetApprovalStatus;

function status(runtimes: WidgetApprovalStatus[], autoApprove = false): WidgetsStatus {
  return {
    autoApprove,
    pending: runtimes.length,
    runtimes,
    unavailable: [],
    exempt: [],
  };
}

describe('runtime rows', () => {
  it('maps judge outcomes onto the panel sections', () => {
    expect(buildRuntimeRow(RUNTIME_REQ())?.section).toBe('needs');
    expect(
      buildRuntimeRow(RUNTIME_REQ({ cause: 'changed_since_approval', approvedDigest: 'a' }))
        ?.section,
    ).toBe('changed');
    expect(
      buildRuntimeRow(RUNTIME_REQ({ cause: 'license_or_vendored_changed', approvedDigest: 'a' }))
        ?.section,
    ).toBe('changed');
    expect(buildRuntimeRow(RUNTIME_REQ({ cause: 'revoked' }))?.section).toBe('revoked');
    const approved = buildRuntimeRow({
      status: 'approved',
      widget: 'fig-part',
      path: 'runtimes/stl-viewer@1',
      digest: 'e'.repeat(64),
      via: 'user',
      declaredOrigins: NO,
      autoApprove: false,
      runtime: { ...INFO },
    });
    expect(approved?.section).toBe('approved');
    expect([approved?.canApprove, approved?.canRevoke]).toEqual([false, true]);
    const auto = buildRuntimeRow({
      status: 'approved',
      widget: 'fig-part',
      path: 'runtimes/stl-viewer@1',
      digest: 'f'.repeat(64),
      via: 'auto',
      declaredOrigins: NO,
      autoApprove: true,
      approvedDigest: 'e'.repeat(64),
      runtime: { ...INFO },
    });
    expect(auto?.section).toBe('approved-auto');
    expect([auto?.canApprove, auto?.canRevoke]).toEqual([false, true]);
  });

  it('enables Approve, Revoke and Forget only where they mean something', () => {
    const needs = buildRuntimeRow(RUNTIME_REQ())!;
    expect([needs.canApprove, needs.canRevoke, needs.canForget]).toEqual([true, false, false]);
    const changed = buildRuntimeRow(
      RUNTIME_REQ({ cause: 'changed_since_approval', approvedDigest: 'a' }),
    )!;
    expect([changed.canApprove, changed.canRevoke, changed.hasApproved]).toEqual([
      true,
      true,
      true,
    ]);
    const revoked = buildRuntimeRow(RUNTIME_REQ({ cause: 'revoked' }))!;
    expect([revoked.canApprove, revoked.canRevoke, revoked.canForget]).toEqual([true, false, true]);
  });

  it('lists an html folder as its anonymous runtime, with the origins it declares', () => {
    const html = RUNTIME_REQ({
      path: 'widgets/sim',
      cause: 'declared_origins_changed',
      approvedDigest: 'a',
      declaredOrigins: { ...NO, frameDomains: ['https://a.org'] },
      approvedOrigins: NO,
      runtime: { ...INFO, reference: 'html:widgets/sim', title: 'widgets/sim', license: '' },
    });
    const rows = buildRuntimeRows(status([RUNTIME_REQ(), html]));
    expect(rows.map((r) => r.ref)).toEqual(['stl-viewer@1', 'html:widgets/sim']);
    expect(rows[1]).toMatchObject({
      section: 'changed',
      origins: ['frames: https://a.org'],
      approvedOrigins: [],
    });
    expect(rows[0]).toMatchObject({ origins: [], approvedOrigins: null });
  });

  it('lists missing and invalid runtimes by ref, never as judged rows', () => {
    const s = status([]);
    s.unavailable = [
      {
        runtime: 'stl-viewer@1',
        widget: 'fig-part',
        path: 'runtimes/stl-viewer@1',
        error: 'runtime stl-viewer@1: not installed in this project',
      },
      {
        runtime: 'heatmap@1',
        widget: 'fig-heat',
        path: 'runtimes/heatmap@1',
        error: 'runtime heatmap@1: contract must be 1, found 2',
      },
      {
        runtime: 'html:figs/sim',
        widget: 'sim',
        path: 'figs/sim',
        error: 'runtime html:figs/sim: figs/sim is not a folder of the project',
      },
    ];
    expect(buildRuntimeRows(s)).toEqual([]);
    expect(runtimeUnavailable(s)).toMatchObject([
      { ref: 'stl-viewer@1', error: 'runtime stl-viewer@1: not installed in this project' },
      { ref: 'heatmap@1', error: 'runtime heatmap@1: contract must be 1, found 2' },
      {
        ref: 'html:figs/sim',
        error: 'runtime html:figs/sim: figs/sim is not a folder of the project',
      },
    ]);
  });
});

describe('runtime model', () => {
  function fakeIo(over: Partial<WidgetsIo> = {}) {
    let current = status([RUNTIME_REQ()]);
    const io = {
      status: vi.fn(async () => current),
      reviewRuntime: vi.fn(async () => ({
        status: current.runtimes[0],
        files: [
          {
            path: 'index.html',
            change: 'modified' as const,
            before: 'a',
            after: 'b',
            binary: false,
          },
        ],
      })),
      decideRuntime: vi.fn(async () => current.runtimes[0]),
      setAutoApprove: vi.fn(async (p: { on: boolean }) => p.on),
      forgetRuntime: vi.fn(async () => undefined),
      ...over,
    } as unknown as WidgetsIo;
    return { io, set: (s: WidgetsStatus) => (current = s) };
  }

  it('drops a read failure once a read succeeds, as after the first compile', async () => {
    const f = fakeIo();
    const status0 = f.io.status;
    f.io.status = vi.fn().mockRejectedValueOnce(new Error('main.tex has no compiled pdf'));
    (f.io.status as ReturnType<typeof vi.fn>).mockImplementation(status0);
    const m = createRuntimeModel(f.io, 'r', 'main.tex');
    await m.refresh();
    expect(m.get().notice).toContain('no compiled pdf');
    await m.refresh();
    expect(m.get().notice).toBeNull();
  });

  it('replaces an unreadable store notice with the next read', async () => {
    const f = fakeIo();
    f.set({ ...status([RUNTIME_REQ()]), storeError: 'approval store unreadable' });
    const m = createRuntimeModel(f.io, 'r', 'main.tex');
    await m.refresh();
    expect(m.get().notice).toBe('approval store unreadable');
    f.set(status([RUNTIME_REQ()]));
    await m.refresh();
    expect(m.get().notice).toBeNull();
  });

  it('toggles auto-approval through the command and re-reads the setting', async () => {
    const f = fakeIo();
    const m = createRuntimeModel(f.io, 'r', 'main.tex');
    await m.refresh();
    f.set(status([RUNTIME_REQ()], true));
    await m.setAutoApprove(true);
    expect(f.io.setAutoApprove).toHaveBeenCalledWith({ rootId: 'r', on: true });
    expect(m.get().status?.autoApprove).toBe(true);
  });

  it('hides a review on request and drops one whose digest the runtime no longer has', async () => {
    const f = fakeIo();
    const m = createRuntimeModel(f.io, 'r', 'main.tex');
    await m.refresh();
    await m.loadReview('stl-viewer@1');
    m.hideReview('stl-viewer@1');
    expect(m.get().reviews['stl-viewer@1']).toBeUndefined();
    await m.loadReview('stl-viewer@1');
    f.set(status([RUNTIME_REQ({ digest: 'd'.repeat(64) })]));
    await m.refresh();
    expect(m.get().reviews['stl-viewer@1']).toBeUndefined();
  });

  it('decides the digest that was reviewed, then refreshes', async () => {
    const f = fakeIo();
    const m = createRuntimeModel(f.io, 'r', 'main.tex');
    await m.refresh();
    await m.loadReview('stl-viewer@1');
    expect(m.get().reviews['stl-viewer@1'].files).toHaveLength(1);
    await m.approve('stl-viewer@1');
    expect(f.io.decideRuntime).toHaveBeenCalledWith({
      rootId: 'r',
      mainRel: 'main.tex',
      runtime: 'stl-viewer@1',
      digest: 'e'.repeat(64),
      decision: 'approved',
    });
    expect(f.io.status).toHaveBeenCalledTimes(2);
  });

  it('forgets a decision through the command, then refreshes', async () => {
    const f = fakeIo();
    const m = createRuntimeModel(f.io, 'r', 'main.tex');
    await m.refresh();
    await m.forget('stl-viewer@1');
    expect(f.io.forgetRuntime).toHaveBeenCalledWith({ rootId: 'r', runtime: 'stl-viewer@1' });
    expect(f.io.status).toHaveBeenCalledTimes(2);
  });

  it('shows the refusal and drops the stale review when the package changed', async () => {
    const f = fakeIo({
      decideRuntime: vi.fn().mockRejectedValue(new Error('changed since review')),
    });
    const m = createRuntimeModel(f.io, 'r', 'main.tex');
    await m.refresh();
    await m.loadReview('stl-viewer@1');
    await m.revoke('stl-viewer@1');
    expect(m.get().notice).toContain('Not revoked: changed since review');
    expect(m.get().reviews['stl-viewer@1']).toBeUndefined();
  });
});

describe('runtime bus events', () => {
  const ev = (event: BusEvent['event']): BusEvent => ({
    scope: 'app',
    kind: 'info',
    actor: 'agent',
    message: '',
    at: 1,
    event,
  });
  it('flags a decision, a waiting runtime, a digest change or the auto switch of this project as a listing refresh', () => {
    expect(
      runtimeEventFor(
        ev({
          action: 'runtime.decided',
          rootId: 'r',
          runtime: 'stl-viewer@1',
          digest: 'e'.repeat(64),
          decision: 'approved',
        }),
        'r',
      ),
    ).toBe(true);
    const waiting = (rootId: string) =>
      ev({
        action: 'runtime.approval-required',
        rootId,
        runtime: 'stl-viewer@1',
        digest: 'e'.repeat(64),
        cause: 'never_approved',
        widgets: ['fig-part'],
      });
    expect(runtimeEventFor(waiting('r'), 'r')).toBe(true);
    expect(runtimeEventFor(waiting('other'), 'r')).toBe(false);
    const changed = ev({
      action: 'widget.digest-changed',
      rootId: 'r',
      path: 'widgets/sim',
      widget: 'sim',
      approvedDigest: 'a',
      digest: 'b',
      cause: 'changed_since_approval',
      autoApproved: true,
    });
    expect(runtimeEventFor(changed, 'r')).toBe(true);
    expect(
      runtimeEventFor(
        ev({ action: 'runtime.forgotten', rootId: 'r', runtime: 'stl-viewer@1' }),
        'r',
      ),
    ).toBe(true);
    expect(
      runtimeEventFor(ev({ action: 'widgets.auto-approve', rootId: 'r', on: true }), 'r'),
    ).toBe(true);
    expect(
      runtimeEventFor(ev({ action: 'widgets.auto-approve', rootId: 'x', on: true }), 'r'),
    ).toBe(false);
  });
});
