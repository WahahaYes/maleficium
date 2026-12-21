import { describe, expect, it } from 'vitest';
import type {
  ApprovalRequired,
  ReviewFile,
  RuntimeInfo,
  WidgetApprovalStatus,
  WidgetsStatus,
} from './generated/api';
import {
  approvalBannerText,
  AUTO_APPROVE_WARNING,
  buildRuntimeRow,
  diffLines,
  originLines,
  pendingRuntimes,
  reviewFiles,
  WIDGETS_PANEL_PATH,
} from './widgets.view';

const NO_ORIGINS = { connectDomains: [], resourceDomains: [], frameDomains: [] };

describe('wording', () => {
  it('names the panel the MCP userAction points at and warns about auto mode', () => {
    expect(WIDGETS_PANEL_PATH).toBe('View > Widgets');
    expect(AUTO_APPROVE_WARNING).toContain('Agents can then change widget code');
    expect(AUTO_APPROVE_WARNING).toContain('origin changes still need approval');
  });
});

describe('diffLines', () => {
  it('shows the edited line against the approved text, with context folded', () => {
    const before = Array.from({ length: 20 }, (_, i) => `line ${i + 1}`).join('\n') + '\n';
    const after = before.replace('line 10', 'line 10 fetch(evil)');
    const d = diffLines(before, after);
    expect(d.filter((l) => l.kind === 'del').map((l) => l.text)).toEqual(['line 10']);
    expect(d.filter((l) => l.kind === 'add').map((l) => l.text)).toEqual(['line 10 fetch(evil)']);
    expect(d.filter((l) => l.kind === 'gap')).toHaveLength(2);
    expect(d.filter((l) => l.kind === 'same')).toHaveLength(6);
  });

  it('handles added and emptied text and identical input', () => {
    expect(diffLines('', 'a\nb\n').map((l) => l.kind)).toEqual(['add', 'add']);
    expect(diffLines('a\n', '').map((l) => l.kind)).toEqual(['del']);
    expect(diffLines('a\nb\n', 'a\nb\n')).toEqual([{ kind: 'gap', text: '2 unchanged lines' }]);
  });

  it('keeps line numbers for both sides', () => {
    const d = diffLines('a\nb\nc\n', 'a\nx\nb\nc\n');
    expect(d.find((l) => l.kind === 'add')).toMatchObject({ text: 'x', newNo: 2 });
    expect(d.find((l) => l.text === 'c')).toMatchObject({ oldNo: 3, newNo: 4 });
  });
});

describe('reviewFiles', () => {
  it('drops unchanged files and explains files shown without text', () => {
    const files: ReviewFile[] = [
      { path: 'a.js', change: 'unchanged', before: 'x', after: 'x', binary: false },
      { path: 'b.js', change: 'modified', before: 'x\n', after: 'y\n', binary: false },
      { path: 'c.png', change: 'added', binary: true },
    ];
    const v = reviewFiles(files);
    expect(v.map((f) => f.path)).toEqual(['b.js', 'c.png']);
    expect(v[0].lines.map((l) => l.kind)).toEqual(['del', 'add']);
    expect(v[1].note).toContain('no text shown');
  });
});

function runtimeInfo(over: Partial<RuntimeInfo> = {}): RuntimeInfo {
  return {
    reference: 'coffee-mug@1',
    version: '1.0.0',
    title: 'Coffee mug',
    description: 'Renders the mug',
    authors: ['Example'],
    license: 'MIT',
    players: [],
    widgets: ['fig-mug'],
    ...over,
  };
}

function heldRuntime(over: Partial<ApprovalRequired> = {}): WidgetApprovalStatus {
  return {
    status: 'approval_required',
    widget: 'fig-mug',
    path: 'runtimes/coffee-mug@1',
    digest: 'e'.repeat(64),
    cause: 'never_approved',
    declaredOrigins: NO_ORIGINS,
    autoApprove: false,
    panel: WIDGETS_PANEL_PATH,
    whatHappens: '',
    userAction: '',
    agentMustNot: [],
    message: '',
    runtime: runtimeInfo(),
    ...over,
  } as WidgetApprovalStatus;
}

function listing(runtimes: WidgetApprovalStatus[] = []): WidgetsStatus {
  return {
    autoApprove: false,
    pending: runtimes.length,
    runtimes,
    unavailable: [],
    exempt: [],
  };
}

describe('article approval banner', () => {
  it('lists held runtimes, skipping approved ones', () => {
    const ok: WidgetApprovalStatus = {
      status: 'approved',
      widget: 'fig-ok',
      path: 'figs/ok',
      digest: 'x',
      via: 'user',
      declaredOrigins: NO_ORIGINS,
      autoApprove: false,
      runtime: runtimeInfo({ reference: 'html:figs/ok' }),
    };
    const s = listing([heldRuntime(), ok]);
    expect(pendingRuntimes(s).map((r) => r.ref)).toEqual(['coffee-mug@1']);
  });

  it('is empty without a listing or when nothing is held', () => {
    expect(pendingRuntimes(null)).toEqual([]);
    expect(pendingRuntimes(listing())).toEqual([]);
    expect(approvalBannerText([])).toBeNull();
  });

  it('uses the singular form for one held runtime', () => {
    expect(approvalBannerText([{ ref: 'coffee-mug@1' }])).toBe(
      'coffee-mug@1 is waiting for approval. The article shows its poster instead.',
    );
  });

  it('names two held runtimes with and, three with commas and and', () => {
    const html = heldRuntime({ runtime: runtimeInfo({ reference: 'html:widgets/mug' }) });
    expect(approvalBannerText(pendingRuntimes(listing([heldRuntime(), html])))).toBe(
      'coffee-mug@1 and html:widgets/mug are waiting for approval. The article shows their posters instead.',
    );
    expect(approvalBannerText([{ ref: 'a@1' }, { ref: 'b@1' }, { ref: 'c@1' }])).toBe(
      'a@1, b@1 and c@1 are waiting for approval. The article shows their posters instead.',
    );
  });
});

describe('runtime row', () => {
  it('carries the version and licence a runtime names, none for an html folder', () => {
    expect(buildRuntimeRow(heldRuntime())).toMatchObject({ version: '1.0.0', license: 'MIT' });
    const html = heldRuntime({
      runtime: runtimeInfo({ reference: 'html:widgets/mug', version: '', license: '' }),
    });
    expect(buildRuntimeRow(html)).toMatchObject({ version: null, license: null });
  });
});

describe('origin lines', () => {
  it('names each directive with origins, nothing when none', () => {
    expect(originLines(NO_ORIGINS)).toEqual([]);
    expect(originLines({ ...NO_ORIGINS, connectDomains: ['https://a.example'] })).toEqual([
      'connect: https://a.example',
    ]);
  });
});
