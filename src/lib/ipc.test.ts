import { describe, it, expect, vi } from 'vitest';
vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
  Channel: class {
    onmessage: (e: unknown) => void = () => {};
  },
}));
import { invoke, type Channel } from '@tauri-apps/api/core';
import { exportBundle, exportJob, exportPreview } from './compile';
import type { SessionEvent } from './generated/api';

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
  it('follows an export to its outcome, even one that ends before the start answers', async () => {
    let channel: Channel<SessionEvent> | null = null;
    const exported = { status: 'success' as const, message: '', exported: null };
    const end = (id: string, message: string) =>
      channel!.onmessage({
        event: 'job',
        root: '1a2b3c4d',
        rev: 1,
        job: {
          id,
          kind: 'bundle',
          main: 'main.tex',
          actor: 'user',
          prechecks: [],
          progress: { firstCompile: false, phase: null, pass: 0, fetched: 0, fetchFailed: 0 },
          state: { type: 'ended', outcome: { kind: 'export', ...exported, message } },
        },
      });
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      if (cmd === 'subscribe') {
        channel = (args as { channel: Channel<SessionEvent> }).channel;
        return null;
      }
      end('job-2', "another client's");
      end('job-1', 'mine');
      const { op } = (args as { req: { op: string } }).req;
      return { op, result: { job: 'job-1' } };
    });
    const started = vi.fn();
    const start = () => exportBundle('1a2b3c4d', 'main.tex', '/out/p', 'folder', true);
    const r = await exportJob(start, started);
    expect(started).toHaveBeenCalledWith('job-1');
    expect(r).toMatchObject({ kind: 'export', message: 'mine' });
    vi.mocked(invoke).mockReset();
  });
});
