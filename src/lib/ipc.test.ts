import { describe, it, expect, vi } from 'vitest';
vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
  Channel: class {
    onmessage: (e: unknown) => void = () => {};
  },
}));
import { invoke, type Channel } from '@tauri-apps/api/core';
import { resolveMainFileTauri, setMainFile } from './mainFile.tauri';
import { compileJob, exportBundle, exportJob, exportPreview, refusedOutcome } from './compile';
import type { JobKind, JobState, Progress, SessionEvent } from './generated/api';

describe('main-file adapter', () => {
  it('resolves through the operation contract', async () => {
    vi.mocked(invoke).mockResolvedValueOnce({
      op: 'mainResolve',
      result: { main: '/r/main.tex', source: 'scan', candidates: [] },
    });
    const res = await resolveMainFileTauri('1a2b3c4d', '/r/ch.tex');
    expect(invoke).toHaveBeenLastCalledWith('call', {
      req: {
        op: 'mainResolve',
        params: { rootId: '1a2b3c4d', openedAbs: '/r/ch.tex' },
      },
    });
    expect(res).toMatchObject({ main: '/r/main.tex', source: 'scan' });
  });
  it('stores the association as a rel under the root id', async () => {
    vi.mocked(invoke).mockResolvedValueOnce({ op: 'mainSet', result: null });
    // The frontend never hashes: it passes the id projectOpen returned, even
    // for non-ASCII roots (UTF-8 backend hash of '/home/josé/thèse').
    await setMainFile('53bf67b2', '/home/josé/thèse', '/home/josé/thèse/chapitres/thèse.tex');
    expect(invoke).toHaveBeenLastCalledWith('call', {
      req: {
        op: 'mainSet',
        params: { rootId: '53bf67b2', rel: 'chapitres/thèse.tex' },
      },
    });
  });
});

describe('paper bundle export adapter', () => {
  it('starts a job with the profile and cap', async () => {
    const started = {
      job: 'job-1',
      mainRel: 'main.tex',
      joined: false,
      prechecks: [],
      unsaved: [],
    };
    vi.mocked(invoke).mockResolvedValueOnce({ op: 'exportBundle', result: started });
    const r = await exportBundle('1a2b3c4d', 'main.tex', '/out/p', 'folder', true);
    expect(invoke).toHaveBeenLastCalledWith('call', {
      req: {
        op: 'exportBundle',
        params: {
          rootId: '1a2b3c4d',
          mainRel: 'main.tex',
          dest: '/out/p',
          profile: 'folder',
          overwrite: true,
        },
      },
    });
    expect(r).toEqual(started);
    // Red control: the service, not the adapter, refuses a destination inside
    // the project, so a refusal comes back as a rejected call.
    vi.mocked(invoke).mockRejectedValueOnce('export destination is inside the project');
    await expect(exportBundle('1a2b3c4d', 'main.tex', '/r/x', 'single-file', true)).rejects.toMatch(
      /inside the project/,
    );
  });
});

describe('preview in browser', () => {
  it('starts a preview job for a project and main file only, opened by the service', async () => {
    const started = {
      job: 'job-2',
      mainRel: 'main.tex',
      joined: false,
      prechecks: [],
      unsaved: [],
    };
    vi.mocked(invoke).mockResolvedValueOnce({ op: 'exportPreview', result: started });
    expect(await exportPreview('1a2b3c4d', 'main.tex')).toEqual(started);
    expect(invoke).toHaveBeenLastCalledWith('call', {
      req: { op: 'exportPreview', params: { rootId: '1a2b3c4d', mainRel: 'main.tex', open: true } },
    });
  });
});

describe('job adapter', () => {
  // The session channel is subscribed once per window and kept.
  let channel: Channel<SessionEvent> | null = null;
  const progress: Progress = {
    firstCompile: false,
    phase: null,
    pass: 0,
    fetched: 0,
    fetchFailed: 0,
  };
  const send = (id: string, state: JobState, kind: JobKind = 'compile', fetched = 0) =>
    channel!.onmessage({
      event: 'job',
      root: '1a2b3c4d',
      rev: 1,
      job: {
        id,
        kind,
        main: 'main.tex',
        actor: 'user',
        prechecks: [],
        progress: { ...progress, fetched },
        state,
      },
    });
  const running: JobState = { type: 'running', sinceMs: 1 };
  const outcome = { ...refusedOutcome(''), status: 'success' as const, failure: null };
  const startedJob = {
    job: 'job-1',
    mainRel: 'main.tex',
    joined: false,
    prechecks: [],
    unsaved: [],
  };
  /** The backend: `onStart` runs as compileStart is asked, `ops` answers the rest. */
  const backend = (onStart: () => void, ops: Record<string, () => unknown> = {}) =>
    vi.mocked(invoke).mockImplementation((cmd, args) => {
      if (cmd === 'subscribe') {
        channel = (args as { channel: Channel<SessionEvent> }).channel;
        return Promise.resolve(null);
      }
      const { op } = (args as { req: { op: string } }).req;
      if (op === 'compileStart' || op === 'exportBundle') {
        onStart();
        return Promise.resolve({ op, result: startedJob });
      }
      return Promise.resolve({ op, result: ops[op]!() });
    });

  it('follows its own job to the outcome, even one that ends before the start answers', async () => {
    backend(() => {
      send('job-1', { type: 'waiting' });
      send('job-2', running, 'compile', 7);
      send('job-1', running, 'compile', 3);
      send('job-1', { type: 'ended', outcome: { kind: 'compile', ...outcome } });
    });
    const fetched: number[] = [];
    const started = vi.fn();
    const r = await compileJob('1a2b3c4d', 'main.tex', {
      started,
      progress: (p) => fetched.push(p.fetched),
      cancelAsked: () => false,
    });
    expect(started).toHaveBeenCalledWith(startedJob);
    expect(fetched).toEqual([3]);
    expect(r).toMatchObject({ status: 'success' });
    vi.mocked(invoke).mockReset();
  });

  it('stops a job whose cancel was asked before its start answered', async () => {
    const cancelled = { ...refusedOutcome('compile cancelled'), status: 'cancelled' as const };
    backend(() => {}, {
      jobCancel: () => {
        const ended = { kind: 'compile' as const, ...cancelled, failure: 'cancelled' as const };
        send('job-1', { type: 'ended', outcome: ended });
        return null;
      },
    });
    const r = await compileJob('1a2b3c4d', 'main.tex', {
      started: () => {},
      progress: () => {},
      cancelAsked: () => true,
    });
    expect(invoke).toHaveBeenCalledWith('call', {
      req: { op: 'jobCancel', params: { job: 'job-1' } },
    });
    expect(r).toMatchObject({ status: 'cancelled' });
    vi.mocked(invoke).mockReset();
  });

  it('follows an export job to its outcome on the same channel', async () => {
    const exported = { status: 'success' as const, message: '', exported: null };
    backend(() =>
      send('job-1', { type: 'ended', outcome: { kind: 'export', ...exported } }, 'bundle'),
    );
    const started = vi.fn();
    const r = await exportJob(
      () => exportBundle('1a2b3c4d', 'main.tex', '/out/p', 'folder', true),
      {
        started,
        progress: () => {},
        cancelAsked: () => false,
      },
    );
    expect(started).toHaveBeenCalledWith(startedJob);
    expect(r).toMatchObject({ kind: 'export', ...exported });
    vi.mocked(invoke).mockReset();
  });
});
