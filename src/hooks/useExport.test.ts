import { createElement } from 'react';
import { renderToString } from 'react-dom/server';
import { beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
  Channel: class {
    onmessage: (e: unknown) => void = () => {};
  },
}));

import { invoke, type Channel } from '@tauri-apps/api/core';
import { useExport } from './useExport';
import { transport } from '../lib/event-transport';
import { setProviders, type FsProvider } from '../lib/fs-provider';
import { PASS_OVERWRITE, type Request, type SessionEvent } from '../lib/generated/api';

/** What is on the disk the core writes to. */
let taken: Set<string>;
/** Each export the core took: its destination. */
let written: string[];
/** The questions the app asked. */
let asked: string[];

/** The core: refuses a taken destination unless told to overwrite. */
function core(channel: { current?: Channel<SessionEvent> }) {
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'subscribe') {
      channel.current = (args as { channel: Channel<SessionEvent> }).channel;
      return null;
    }
    const { op, params } = (args as { req: Request }).req;
    if (op !== 'exportPdf' && op !== 'exportZip' && op !== 'exportBundle') throw new Error(op);
    const { dest, overwrite } = params;
    // Tauri rejects with the core's error as a plain string.
    if (taken.has(dest) && !overwrite) throw `${dest} already exists: ${PASS_OVERWRITE}`;
    written.push(dest);
    if (op !== 'exportBundle') return { op, result: { path: dest, bytes: 1, files: [] } };
    const exported = { path: dest, profile: params.profile, bytes: 1, widgets: 0, warnings: [] };
    channel.current?.onmessage({
      event: 'job',
      job: 'j1',
      kind: 'bundle',
      root: 'p1',
      main: 'main.tex',
      actor: 'user',
      update: { type: 'done', kind: 'export', status: 'success', message: '', exported },
    });
    const started = { job: 'j1', mainRel: 'main.tex', joined: false, prechecks: [], unsaved: [] };
    return { op, result: started };
  });
}

/** The hook's handlers, with dialogs that give `picked` and answer `replace`. */
function exporter(picked: string, replace: boolean) {
  setProviders({
    fs: {} as FsProvider,
    dialog: {
      openDirectory: async () => picked,
      saveFile: async () => picked,
      confirm: async ({ message }) => {
        asked.push(message);
        return replace;
      },
    },
  });
  const held: { hook?: ReturnType<typeof useExport> } = {};
  const Host = () => {
    held.hook = useExport({
      pdf: { rootId: 'p1', rootPath: '/p', mainRel: 'main.tex' },
      project: { rootId: 'p1', path: '/p' },
    });
    return null;
  };
  renderToString(createElement(Host));
  return held.hook!;
}

const channel: { current?: Channel<SessionEvent> } = {};
const actions = () =>
  transport()
    .snapshot()
    .map((e) => e.event.action);

beforeEach(() => {
  transport().clear();
  taken = new Set();
  written = [];
  asked = [];
  core(channel);
});

describe('an export over something that is there', () => {
  const kinds = [
    ['pdf', '/out/paper', '/out/paper.pdf', 'export.done'],
    ['zip', '/out/a.b', '/out/a.b.zip', 'export.done'],
    ['single-file', '/out/paper.', '/out/paper.html', 'bundle.exported'],
    ['folder', '/out', '/out/main-bundle', 'bundle.exported'],
  ] as const;
  const run = (kind: (typeof kinds)[number][0], picked: string, replace: boolean) => {
    const e = exporter(picked, replace);
    if (kind === 'pdf') return e.exportPdfAs();
    return kind === 'zip' ? e.exportZipAs() : e.exportBundleAs(kind);
  };

  it.each(kinds)('asks once for a %s the system did not ask about', async (...row) => {
    const [kind, picked, dest, done] = row;
    await run(kind, picked, false);
    expect([asked, written, actions()]).toEqual([[], [dest], [done]]);

    taken.add(dest);
    await run(kind, picked, false);
    expect(asked).toEqual([expect.stringContaining(dest)]);
    expect([written, actions()]).toEqual([[dest], [done]]);

    await run(kind, picked, true);
    expect(asked).toHaveLength(2);
    expect([written, actions()]).toEqual([
      [dest, dest],
      [done, done],
    ]);
  });

  it('leaves the question to the system for the name it gave', async () => {
    for (const [kind, dest] of [
      ['pdf', '/out/paper.PDF'],
      ['zip', '/out/paper.zip'],
      ['single-file', '/out/paper.html'],
    ] as const) {
      taken.add(dest);
      await run(kind, dest, false);
      expect(written[written.length - 1]).toBe(dest);
    }
    expect(asked).toEqual([]);
  });

  it('reports another refusal and asks nothing', async () => {
    vi.mocked(invoke).mockRejectedValueOnce('export destination is inside the project');
    await run('pdf', '/p/paper', true);
    expect([asked, actions()]).toEqual([[], ['export.failed']]);
  });
});
