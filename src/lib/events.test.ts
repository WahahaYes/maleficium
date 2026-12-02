import { describe, it, expect, beforeEach } from 'vitest';
import * as events from './events';
import { transport } from './event-transport';
import type { BusEvent } from './generated/events';

describe('events bus', () => {
  beforeEach(() => {
    transport().clear();
  });

  it('assigns Date.now-ish at when omitted', () => {
    const before = Date.now();
    const e = events.emit({
      scope: 'app',
      kind: 'info',
      actor: 'system',
      message: 'hello',
      event: { action: 'file.load', path: 'p' },
    });
    const after = Date.now();
    expect(e.at).toBeGreaterThanOrEqual(before);
    expect(e.at).toBeLessThanOrEqual(after);
  });

  it('preserves explicit at', () => {
    const explicitAt = 12345;
    const e = events.emit({
      scope: 'app',
      kind: 'info',
      actor: 'system',
      message: 'hello',
      at: explicitAt,
      event: { action: 'file.load', path: 'p' },
    });
    expect(e.at).toBe(explicitAt);
  });

  it('keeps only 500 events, evicting oldest', () => {
    transport().clear();
    for (let i = 1; i <= 600; i++) {
      events.emit({
        scope: 'app',
        kind: 'info',
        actor: 'system',
        message: `m${i}`,
        event: { action: 'file.load', path: 'p' },
      });
    }
    const list = transport().snapshot();
    expect(list.length).toBe(500);
    expect(list[0].message).toBe('m101');
    expect(list[list.length - 1].message).toBe('m600');
  });

  it('subscriber receives events, unsub stops delivery', () => {
    transport().clear();
    const received: BusEvent[] = [];
    const unsub = transport().subscribe((e) => {
      received.push(e);
    });
    events.emit({
      scope: 'app',
      kind: 'info',
      actor: 'system',
      message: 'first',
      event: { action: 'file.load', path: 'p' },
    });
    events.emit({
      scope: 'app',
      kind: 'info',
      actor: 'system',
      message: 'second',
      event: { action: 'file.load', path: 'p' },
    });
    expect(received.length).toBe(2);
    expect(received[0].message).toBe('first');
    expect(received[1].message).toBe('second');
    unsub();
    events.emit({
      scope: 'app',
      kind: 'info',
      actor: 'system',
      message: 'third',
      event: { action: 'file.load', path: 'p' },
    });
    expect(received.length).toBe(2);
  });

  it('clear empties the list', () => {
    transport().clear();
    events.emit({
      scope: 'app',
      kind: 'info',
      actor: 'system',
      message: 'test',
      event: { action: 'file.load', path: 'p' },
    });
    expect(transport().snapshot().length).toBe(1);
    transport().clear();
    expect(transport().snapshot().length).toBe(0);
  });

  it('renders newest 100 oldest-first, passes short lists through', () => {
    transport().clear();
    for (let i = 1; i <= 250; i++) {
      events.emit({
        scope: 'app',
        kind: 'info',
        actor: 'system',
        message: `m${i}`,
        event: { action: 'file.load', path: 'p' },
      });
    }
    const tail = events.tailEvents(transport().snapshot());
    expect(tail.length).toBe(100);
    expect(tail[0].message).toBe('m151');
    expect(tail[tail.length - 1].message).toBe('m250');
    const short = events.tailEvents(transport().snapshot().slice(0, 3));
    expect(short.map((e) => e.message)).toEqual(['m1', 'm2', 'm3']);
  });

  it('skips diagnostic events, counting the cap over visible rows', () => {
    transport().clear();
    const emitAs = (message: string, event: BusEvent['event']) =>
      events.emit({ scope: 'app', kind: 'info', actor: 'system', message, event });
    emitAs('probe', { action: 'compile.frame-probe', maxFrameMs: 170 });
    emitAs('ordinary', { action: 'file.load', path: 'p' });
    emitAs('render', { action: 'preview.page-render', page: 3, ms: 40, width: 1, height: 1 });
    const snap = transport().snapshot();
    expect(events.visibleEvents(snap).map((e) => e.message)).toEqual(['ordinary']);
    expect(events.tailEvents(snap).map((e) => e.message)).toEqual(['ordinary']);

    transport().clear();
    for (let i = 1; i <= 150; i++) {
      emitAs(`m${i}`, { action: 'file.load', path: 'p' });
      emitAs(`d${i}`, { action: 'tree.load', rows: 1, ms: 1, deep: false });
    }
    const tail = events.tailEvents(transport().snapshot());
    expect(tail.length).toBe(100);
    expect(tail.every((e) => e.event.action === 'file.load')).toBe(true);
    expect(tail[0].message).toBe('m51');
    expect(tail[tail.length - 1].message).toBe('m150');
    expect(
      transport()
        .snapshot()
        .some((e) => e.event.action === 'tree.load'),
    ).toBe(true);
  });

  it("captions a compile divider with the target's file name and the time", () => {
    const at = 1_700_000_000_000;
    const time = new Date(at).toLocaleTimeString();
    expect(events.compileDividerCaption('/home/me/paper/main.tex', at)).toBe(
      `Compile main.tex · ${time}`,
    );
    expect(events.compileDividerCaption('C:\\Users\\me\\paper\\main.tex', at)).toBe(
      `Compile main.tex · ${time}`,
    );
    expect(events.compileDividerCaption('main.tex', at)).toBe(`Compile main.tex · ${time}`);
  });

  describe('errorText', () => {
    it('cuts at 200 by default, honours a length, and stringifies', () => {
      expect(events.errorText('x'.repeat(300))).toBe('x'.repeat(200));
      expect(events.errorText('x'.repeat(300), 120)).toBe('x'.repeat(120));
      expect(events.errorText('short')).toBe('short');
      expect(events.errorText(new Error('boom'))).toBe('Error: boom');
    });
  });

  describe('emitFailure', () => {
    it('appends the cut error to the message and fills the event error field', () => {
      const long = 'x'.repeat(300);
      const e = events.emitFailure('fs', 'user', 'rename failed', long, {
        action: 'file.rename-failed',
        from: 'a.tex',
      });
      expect(e.message).toBe('rename failed: ' + 'x'.repeat(120));
      expect(e.scope).toBe('fs');
      expect(e.actor).toBe('user');
      expect(e.kind).toBe('error');
      expect(e.event).toEqual({
        action: 'file.rename-failed',
        from: 'a.tex',
        error: 'x'.repeat(200),
      });
      expect(transport().snapshot()[transport().snapshot().length - 1]).toBe(e);
    });

    it('stringifies the thrown value and honours an overridden kind', () => {
      const e = events.emitFailure(
        'compile',
        'system',
        'cancel failed',
        new Error('boom'),
        { action: 'compile.cancel-failed' },
        'warn',
      );
      expect(e.kind).toBe('warn');
      expect(e.message).toBe('cancel failed: Error: boom');
      expect(e.event).toEqual({ action: 'compile.cancel-failed', error: 'Error: boom' });
    });
  });
});
