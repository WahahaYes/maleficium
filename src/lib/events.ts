// events.ts — the app bus front door: every surface reports here with a
// typed event. Delivery and retention live behind `transport()`.
//
// Payload types are generated from the Rust catalog (src-tauri/events);
// nothing here declares an event shape of its own.

import { transport } from './event-transport';
import type { Actor, AppEvent, BusEvent, EventKind, EventScope } from './generated/events';

/** An emit: `at` defaults to now. */
type EmitInput = Omit<BusEvent, 'at'> & { at?: number };

export function emit(e: EmitInput): BusEvent {
  const full: BusEvent = { ...e, at: e.at ?? Date.now() };
  transport().publish(full);
  return full;
}

/** The actions whose payload reports a caught error in an `error` field. */
export type FailureAction = Extract<AppEvent, { error: string }>['action'];

/**
 * Emit a caught error: the message is `message: <error>` cut to 120 characters
 * of error, and the event's `error` field carries up to 200.
 */
export function emitFailure<A extends FailureAction>(
  scope: EventScope,
  actor: Actor,
  message: string,
  e: unknown,
  event: Omit<Extract<AppEvent, { action: A }>, 'error'> & { action: A },
  kind: Extract<EventKind, 'error' | 'warn'> = 'error',
): BusEvent {
  return emit({
    scope,
    kind,
    actor,
    message: message + ': ' + String(e).slice(0, 120),
    event: { ...event, error: String(e).slice(0, 200) } as AppEvent,
  });
}

/** The event's payload when it carries `action`, else null. */
export function eventOf<A extends AppEvent['action']>(
  e: BusEvent,
  action: A,
): Extract<AppEvent, { action: A }> | null {
  return e.event.action === action ? (e.event as Extract<AppEvent, { action: A }>) : null;
}

// Rendered window over the retained events: newest 100, oldest first.
export const STREAM_CAP = 100;
export function tailEvents(evts: BusEvent[]): BusEvent[] {
  return evts.slice(-STREAM_CAP);
}
