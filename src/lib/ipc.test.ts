import { describe, it, expect, vi } from 'vitest';
vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
  Channel: class {
    onmessage: (e: unknown) => void = () => {};
  },
}));
import { invoke, type Channel } from '@tauri-apps/api/core';
import { resolveMainFileTauri, setMainFile } from './mainFile.tauri';
import { compileJob, exportBundle, previewInBrowser, refusedOutcome } from './compile';
import type { JobUpdate, SessionEvent } from './generated/api';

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
  it('sends the profile and cap and nothing that could approve a download', async () => {
    const done = {
      path: '/out/p',
      profile: 'folder',
      bytes: 10,
      widgets: 1,
      assets: 2,
      warnings: [],
    };
    vi.mocked(invoke).mockResolvedValueOnce({ op: 'exportBundle', result: done });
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
    expect(r).toEqual(done);
    // Red control: the core, not the adapter, refuses a destination inside
    // the project, so a refusal comes back as a rejected call.
    vi.mocked(invoke).mockRejectedValueOnce('export destination is inside the project');
    await expect(exportBundle('1a2b3c4d', 'main.tex', '/r/x', 'single-file')).rejects.toMatch(
      /inside the project/,
    );
  });
});

describe('preview in browser', () => {
  it('asks the desktop command for a project and main file only', async () => {
    const done = { path: '/data/previews/ab/index.html', profile: 'single-file' };
    vi.mocked(invoke).mockResolvedValueOnce(done);
    expect(await previewInBrowser('1a2b3c4d', 'main.tex')).toEqual(done);
    expect(invoke).toHaveBeenLastCalledWith('preview_in_browser', {
      rootId: '1a2b3c4d',
      mainRel: 'main.tex',
    });
    vi.mocked(invoke).mockRejectedValueOnce('main.tex has no compiled pdf');
    await expect(previewInBrowser('1a2b3c4d', 'main.tex')).rejects.toMatch(/compiled pdf/);
  });
});

describe('compile job adapter', () => {
  it('follows its own job to the outcome, even one that ends before the start answers', async () => {
    let channel: Channel<SessionEvent> | null = null;
    const event = (job: string, update: JobUpdate): SessionEvent => ({
      event: 'job',
      job,
      kind: 'compile',
      root: '1a2b3c4d',
      main: 'main.tex',
      actor: 'user',
      update,
    });
    const outcome = { ...refusedOutcome(''), status: 'success' as const, failure: null };
    vi.mocked(invoke).mockImplementation((cmd, args) => {
      if (cmd === 'subscribe') {
        channel = (args as { channel: Channel<SessionEvent> }).channel;
        return Promise.resolve(null);
      }
      // The job runs to its end before its start answers.
      const send = (e: SessionEvent) => channel!.onmessage(e);
      send(event('job-2', { type: 'line', stream: 'stdout', text: 'other' }));
      send(event('job-1', { type: 'line', stream: 'stdout', text: 'mine' }));
      send(event('job-1', { type: 'done', ...outcome }));
      return Promise.resolve({
        op: 'compileStart',
        result: { job: 'job-1', joined: false, prechecks: [] },
      });
    });
    const lines: string[] = [];
    const started = vi.fn();
    const r = await compileJob('1a2b3c4d', 'main.tex', {
      started,
      line: (l) => lines.push(l.text),
    });
    expect(started).toHaveBeenCalledWith({ job: 'job-1', joined: false, prechecks: [] });
    expect(lines).toEqual(['mine']);
    expect(r).toMatchObject({ status: 'success' });
    vi.mocked(invoke).mockReset();
  });
});
