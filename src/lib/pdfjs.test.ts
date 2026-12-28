import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const { mockGetDocument } = vi.hoisted(() => ({ mockGetDocument: vi.fn() }));

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
vi.mock('pdfjs-dist/legacy/build/pdf.mjs', () => ({
  PDFWorker: { create: ({ port }: { port: unknown }) => ({ port }) },
  TextLayer: class FakeTextLayer {},
  getDocument: (...args: unknown[]) => mockGetDocument(...args),
}));

import { invoke } from '@tauri-apps/api/core';
import { fileIn } from './projectFile';

const destroy = vi.fn(async () => {});

type ErrorListener = (e: Event) => void;

// The module worker's load failure: constructed, then a bare 'error'.
class FakeWorker {
  static instances: FakeWorker[] = [];
  private listeners = new Map<string, ErrorListener[]>();
  terminated = false;
  constructor(
    readonly url: URL,
    readonly options?: WorkerOptions,
  ) {
    FakeWorker.instances.push(this);
  }
  addEventListener(type: string, cb: ErrorListener): void {
    this.listeners.set(type, [...(this.listeners.get(type) ?? []), cb]);
  }
  removeEventListener(type: string, cb: ErrorListener): void {
    this.listeners.set(
      type,
      (this.listeners.get(type) ?? []).filter((c) => c !== cb),
    );
  }
  terminate(): void {
    this.terminated = true;
  }
  fireError(e: Event): void {
    [...(this.listeners.get('error') ?? [])].forEach((cb) => cb(e));
  }
}

// A module reset gives pdfjs a fresh worker cache.
async function freshPdfjs() {
  vi.resetModules();
  FakeWorker.instances.length = 0;
  return await import('./pdfjs');
}

beforeEach(() => {
  vi.stubGlobal('Worker', FakeWorker);
  mockGetDocument.mockReset();
  destroy.mockClear();
  mockGetDocument.mockReturnValue({ promise: new Promise(() => {}), destroy });
});

afterEach(() => {
  vi.unstubAllGlobals();
});

it('frees a file that does not open', async () => {
  const pdfjs = await freshPdfjs();
  mockGetDocument.mockReturnValue({ promise: Promise.reject(new Error('not a PDF')), destroy });
  await expect(pdfjs.openPdfFromBytes(new Uint8Array([1]))).rejects.toThrow('not a PDF');
  expect(destroy).toHaveBeenCalledOnce();
});

describe('pdf worker load failure', () => {
  it('rejects the open instead of hanging', async () => {
    const pdfjs = await freshPdfjs();
    const pending = pdfjs.openPdfFromBytes(new Uint8Array([1, 2, 3]));
    await vi.waitFor(() => expect(FakeWorker.instances.length).toBe(1));
    FakeWorker.instances[0].fireError(new Event('error'));
    // What usePdfDocument renders as `Failed to load PDF: <this>`.
    await expect(pending).rejects.toThrow('pdf worker failed to load');
    expect(FakeWorker.instances[0].terminated).toBe(true);
  });

  it('shares one worker between concurrent callers', async () => {
    const pdfjs = await freshPdfjs();
    const handle = pdfjs.getPdfJs();
    const pending = pdfjs.openPdfFromBytes(new Uint8Array([1]));
    await vi.waitFor(() => expect(FakeWorker.instances.length).toBe(1));
    FakeWorker.instances[0].fireError(new Event('error'));
    await expect(handle).resolves.toBeDefined();
    await expect(pending).rejects.toThrow('pdf worker failed to load');
    expect(FakeWorker.instances.length).toBe(1);
  });

  it('retries with a fresh worker after a failure', async () => {
    const pdfjs = await freshPdfjs();
    const first = pdfjs.openPdfFromBytes(new Uint8Array([9]));
    await vi.waitFor(() => expect(FakeWorker.instances.length).toBe(1));
    FakeWorker.instances[0].fireError(new Event('error'));
    await expect(first).rejects.toThrow('pdf worker failed to load');
    mockGetDocument.mockReturnValue({ promise: Promise.resolve({ numPages: 3 }) });
    const doc = await pdfjs.openPdfFromBytes(new Uint8Array([9]));
    expect(doc.numPages).toBe(3);
    expect(FakeWorker.instances.length).toBe(2);
  });

  it('opens a file of the project by its bytes, never a URL', async () => {
    const pdfjs = await freshPdfjs();
    const data = new Uint8Array([37]);
    vi.mocked(invoke).mockResolvedValueOnce(data.buffer);
    mockGetDocument.mockReturnValue({ promise: Promise.resolve({ numPages: 1 }) });
    const doc = await pdfjs.openPdfSource(fileIn('p1', 'fig.pdf'), null);
    expect(doc.numPages).toBe(1);
    expect(mockGetDocument).toHaveBeenCalledWith({ data, worker: expect.anything() });
    const req = { op: 'fileReadBytes', params: { rootId: 'p1', rel: 'fig.pdf' } };
    expect(invoke).toHaveBeenCalledWith('blob', { req });
  });
});
