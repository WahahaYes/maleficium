// service.tauri.ts — desktop transport for the operation contract: one
// Tauri command carrying every JSON operation, one carrying every raw-bytes
// operation, and one channel carrying the session's events.

import { Channel, invoke } from '@tauri-apps/api/core';
import type {
  BlobParams,
  OpParams,
  OpResult,
  Request,
  Response,
  SessionEvent,
} from './generated/api';

/** Run one operation; rejects with the service's error string. */
export async function request<K extends keyof OpResult>(
  op: K,
  params: OpParams[K],
): Promise<OpResult[K]> {
  const req = { op, params } as Request;
  const resp = await invoke<Response>('call', { req });
  const got = (resp as { op: string }).op;
  if (got !== op) throw new Error(`backend returned ${got} for ${String(op)}`);
  return (resp as unknown as { result: OpResult[K] }).result;
}

/** Read one blob's raw bytes; rejects with the service's error string. */
export async function blob<K extends keyof BlobParams>(
  op: K,
  params: BlobParams[K],
): Promise<Uint8Array> {
  return new Uint8Array(await invoke<ArrayBuffer>('blob', { req: { op, params } }));
}

/**
 * Have `hear` told of every session event from now on, first of how things are.
 * Rejects when the session cannot stream to this window.
 */
export async function subscribe(hear: (e: SessionEvent) => void): Promise<void> {
  await invoke('subscribe', { channel: new Channel<SessionEvent>(hear) });
}
