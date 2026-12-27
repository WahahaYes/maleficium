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
import { bindProjectRoot, setProviders, type FsProvider } from '../lib/fs-provider';
import { PASS_OVERWRITE, type Request, type SessionEvent } from '../lib/generated/api';
import { workspace } from '../lib/workspace';

/** What is on the disk the service writes to. */
let taken: Set<string>;
/** Each file the service saved and export it took: its path. */
let written: string[];
/** What the service warns of in the pdf it exports. */
let warning: string | undefined;
/** Whether the project's files refuse a save. */
let locked: boolean;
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
    if (op === 'fileSave') {
      if (locked) throw 'write failed';
      written.push(params.rel);
      return { op, result: { status: 'unchanged' } };
    }
    if (op === 'sessionInfo') return { op, result: {} };
    if (op !== 'exportPdf' && op !== 'exportZip' && op !== 'exportBundle') throw new Error(op);
    const { dest, overwrite } = params;
    // Tauri rejects with the service's error as a plain string.
    if (taken.has(dest) && !overwrite) throw `${dest} already exists: ${PASS_OVERWRITE}`;
    written.push(dest);
    if (op !== 'exportBundle') return { op, result: { path: dest, bytes: 1, files: [], warning } };
    const exported = { path: dest, profile: params.profile, bytes: 1, widgets: 0, warnings: [] };
    channel.current?.onmessage({
      event: 'job',
      rootId: 'p1',
      rev: 1,
      job: {
        id: 'j1',
        kind: 'bundle',
        main: 'main.tex',
        actor: 'user',
        prechecks: [],
        progress: { phase: null, pass: 0 },
        state: {
          type: 'ended',
          outcome: { kind: 'export', status: 'success', message: '', exported },
        },
      },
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
      refuse: async () => {},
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
const said = () => workspace.get().status;

beforeEach(() => {
  taken = new Set();
  written = [];
  warning = undefined;
  locked = false;
  asked = [];
  service(channel);
});

it('asks once before it replaces what the save dialog did not ask about, and says what it wrote', async () => {
  // The app completes the name, or picks the folder's: it asks, and Cancel writes nothing.
  for (const [picked, dest, what, run] of [
    ['/out/paper', '/out/paper.pdf', 'pdf', (e) => e.exportPdfAs()],
    ['/out', '/out/main-bundle', 'a folder bundle', (e) => e.exportBundleAs('folder')],
  ] as [string, string, string, (e: ReturnType<typeof useExport>) => Promise<void>][]) {
    taken.add(dest);
    await run(exporter(picked, false));
    expect([asked, written]).toEqual([[expect.stringContaining(dest)], []]);
    await run(exporter(picked, true));
    expect([asked.length, written]).toEqual([2, [dest]]);
    expect(said()).toBe(`exported ${what} to ${dest} (1 bytes)`);
    asked = [];
    written = [];
  }
  // The save dialog has asked about the name it gave.
  taken.add('/out/paper.PDF');
  await exporter('/out/paper.PDF', false).exportPdfAs();
  expect([asked, written]).toEqual([[], ['/out/paper.PDF']]);
  // A pdf older than the last compile is written, and the status says so.
  warning = 'this PDF is older';
  await exporter('/out/paper.PDF', false).exportPdfAs();
  expect(said()).toMatch(/exported pdf to .*: this PDF is older$/);
});

it('saves every open file before the zip, and exports none when one cannot be saved', async () => {
  bindProjectRoot('p1', '/p');
  workspace.openBuffer('/p/ch.tex', 'old');
  workspace.setText('/p/ch.tex', 'replaced');
  workspace.openBuffer('/p/main.tex', 'showing');
  locked = true;
  await exporter('/out/p.zip', false).exportZipAs();
  expect(written).toEqual([]);
  expect(said()).toBe('export zip failed: save failed: /p/ch.tex (write failed)');
  locked = false;
  await exporter('/out/p.zip', false).exportZipAs();
  expect(written).toEqual(['ch.tex', '/out/p.zip']);
});
