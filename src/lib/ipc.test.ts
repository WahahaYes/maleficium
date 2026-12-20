import { describe, it, expect, vi } from 'vitest';
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
import { invoke } from '@tauri-apps/api/core';
import { resolveMainFileTauri, setMainFile } from './mainFile.tauri';
import { exportBundle, exportCancel, exportOutcome, exportPreview } from './compile';

describe('main-file adapter', () => {
  it('resolves through the core contract', async () => {
    vi.mocked(invoke).mockResolvedValueOnce({
      op: 'mainResolve',
      result: { main: '/r/main.tex', source: 'scan', candidates: [] },
    });
    const res = await resolveMainFileTauri('1a2b3c4d', '/r/ch.tex');
    expect(invoke).toHaveBeenLastCalledWith('core_request', {
      req: {
        op: 'mainResolve',
        params: { rootId: '1a2b3c4d', openedAbs: '/r/ch.tex' },
      },
    });
    expect(res).toMatchObject({ mainFile: '/r/main.tex', source: 'scan' });
  });
  it('stores the association as a rel under the grant root id', async () => {
    vi.mocked(invoke).mockResolvedValueOnce({ op: 'mainSetAssociation', result: null });
    // The frontend never hashes: it passes the id the grant returned, even
    // for non-ASCII roots (UTF-8 backend hash of '/home/josé/thèse').
    await setMainFile('53bf67b2', '/home/josé/thèse', '/home/josé/thèse/chapitres/thèse.tex');
    expect(invoke).toHaveBeenLastCalledWith('core_request', {
      req: {
        op: 'mainSetAssociation',
        params: { rootId: '53bf67b2', rel: 'chapitres/thèse.tex' },
      },
    });
  });
});

describe('paper bundle export adapter', () => {
  it('starts a job with the profile and cap and nothing that could approve a download', async () => {
    const started = { job: 'job-1', joined: false, prechecks: [] };
    vi.mocked(invoke).mockResolvedValueOnce({ op: 'exportBundle', result: started });
    const r = await exportBundle('1a2b3c4d', 'main.tex', '/out/p', 'folder');
    expect(invoke).toHaveBeenLastCalledWith('core_request', {
      req: {
        op: 'exportBundle',
        params: {
          rootId: '1a2b3c4d',
          mainRel: 'main.tex',
          dest: '/out/p',
          profile: 'folder',
          sizeCapBytes: null,
        },
      },
    });
    expect(r).toEqual(started);
    // Red control: the core, not the adapter, refuses a destination inside
    // the project, so a refusal comes back as a rejected call.
    vi.mocked(invoke).mockRejectedValueOnce('export destination is inside the project');
    await expect(exportBundle('1a2b3c4d', 'main.tex', '/r/x', 'single-file')).rejects.toMatch(
      /inside the project/,
    );
  });

  it('polls the job until it ends and cancels it by id', async () => {
    const outcome = {
      kind: 'export',
      status: 'cancelled',
      message: 'export cancelled',
      exported: null,
    };
    const progress = { phase: null, fetched: 0, fetchFailed: 0 };
    vi.mocked(invoke)
      .mockResolvedValueOnce({ op: 'jobPoll', result: { lines: [], progress, outcome: null } })
      .mockResolvedValueOnce({ op: 'jobPoll', result: { lines: [], progress, outcome } });
    expect(await exportOutcome('job-1')).toEqual(outcome);
    expect(invoke).toHaveBeenLastCalledWith('core_request', {
      req: { op: 'jobPoll', params: { job: 'job-1', waitMs: 60_000, tail: 0 } },
    });
    vi.mocked(invoke).mockResolvedValueOnce({ op: 'jobCancel', result: null });
    await exportCancel('job-1');
    expect(invoke).toHaveBeenLastCalledWith('core_request', {
      req: { op: 'jobCancel', params: { job: 'job-1' } },
    });
  });
});

describe('preview in browser', () => {
  it('starts a preview job for a project and main file only, opened by the core', async () => {
    const started = { job: 'job-2', joined: false, prechecks: [] };
    vi.mocked(invoke).mockResolvedValueOnce({ op: 'exportPreview', result: started });
    expect(await exportPreview('1a2b3c4d', 'main.tex')).toEqual(started);
    expect(invoke).toHaveBeenLastCalledWith('core_request', {
      req: { op: 'exportPreview', params: { rootId: '1a2b3c4d', mainRel: 'main.tex', open: true } },
    });
  });
});
