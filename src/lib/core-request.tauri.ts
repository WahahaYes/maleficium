// core-request.tauri.ts — desktop transport for the core operation
// contract: one generic Tauri command carrying every JSON operation, one
// carrying every raw-bytes operation, and one channel carrying the
// session's events.

import { Channel, invoke } from '@tauri-apps/api/core';
import type {
  BlobParams,
  OpParams,
  OpResult,
  Request,
  Response,
  SessionEvent,
} from './generated/api';

/** Run one core operation; rejects with the core's error string. */
export async function request<K extends keyof OpResult>(
  op: K,
  params: OpParams[K],
): Promise<OpResult[K]> {
  const req = { op, params } as Request;
  const resp = await invoke<Response>('core_request', { req });
  const got = (resp as { op: string }).op;
  if (got !== op) throw new Error(`backend returned ${got} for ${String(op)}`);
  return (resp as unknown as { result: OpResult[K] }).result;
}

/** Read one blob's raw bytes; rejects with the core's error string. */
export async function blob<K extends keyof BlobParams>(
  op: K,
  params: BlobParams[K],
): Promise<Uint8Array> {
  return new Uint8Array(await invoke<ArrayBuffer>('blob', { req: { op, params } }));
}

const listeners = new Set<(e: SessionEvent) => void>();
let channel: Promise<unknown> | null = null;

/**
 * Hear every later session event. Resolves, once the session streams to
 * this window, to the unsubscribe; rejects when it cannot.
 */
export async function subscribe(cb: (e: SessionEvent) => void): Promise<() => void> {
  if (!channel) {
    const ch = new Channel<SessionEvent>();
    ch.onmessage = (e) => {
      for (const l of listeners) l(e);
    };
    channel = invoke('subscribe', { channel: ch }).catch((e: unknown) => {
      channel = null;
      throw e;
    });
  }
  await channel;
  listeners.add(cb);
  return () => {
    listeners.delete(cb);
  };
}
