import { createElement } from 'react';
import { renderToString } from 'react-dom/server';
import { beforeEach, expect, it, vi } from 'vitest';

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

/** What is on the disk the service writes to. */
let taken: Set<string>;
/** Each export the service took: its destination. */
let written: string[];
/** What the service warns of in the pdf it exports. */
let warning: string | undefined;
/** The questions the app asked. */
let asked: string[];

/** The service: refuses a taken destination unless told to overwrite. */
function service(channel: { current?: Channel<SessionEvent> }) {
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'subscribe') {
      channel.current = (args as { channel: Channel<SessionEvent> }).channel;
      return null;
    }
    const { op, params } = (args as { req: Request }).req;
    if (op !== 'exportPdf' && op !== 'exportBundle') throw new Error(op);
    const { dest, overwrite } = params;
    // Tauri rejects with the service's error as a plain string.
    if (taken.has(dest) && !overwrite) throw `${dest} already exists: ${PASS_OVERWRITE}`;
    written.push(dest);
    if (op !== 'exportBundle') return { op, result: { path: dest, bytes: 1, files: [], warning } };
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
const lastEvent = () => transport().snapshot().slice(-1)[0];

beforeEach(() => {
  transport().clear();
  taken = new Set();
  written = [];
  warning = undefined;
  asked = [];
  service(channel);
});

it('asks once before it replaces what the save dialog did not ask about, and logs what it wrote', async () => {
  // The app completes the name, or picks the folder's: it asks, and Cancel writes nothing.
  for (const [picked, dest, run] of [
    ['/out/paper', '/out/paper.pdf', (e) => e.exportPdfAs()],
    ['/out', '/out/main-bundle', (e) => e.exportBundleAs('folder')],
  ] as [string, string, (e: ReturnType<typeof useExport>) => Promise<void>][]) {
    taken.add(dest);
    await run(exporter(picked, false));
    expect([asked, written]).toEqual([[expect.stringContaining(dest)], []]);
    await run(exporter(picked, true));
    expect([asked.length, written]).toEqual([2, [dest]]);
    asked = [];
    written = [];
  }
  expect(actions()).toEqual(['export.done', 'bundle.exported']);
  // The save dialog has asked about the name it gave.
  taken.add('/out/paper.PDF');
  await exporter('/out/paper.PDF', false).exportPdfAs();
  expect([asked, written]).toEqual([[], ['/out/paper.PDF']]);
  expect(lastEvent().kind).toBe('success');
  // A pdf of an earlier compile is written, and the log says which it is.
  warning = 'this PDF is from an earlier one';
  await exporter('/out/paper.PDF', false).exportPdfAs();
  expect(lastEvent()).toMatchObject({
    kind: 'warn',
    message: expect.stringMatching(/exported pdf to .*: this PDF is from an earlier one$/),
  });
});
