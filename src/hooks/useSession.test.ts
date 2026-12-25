import { createElement } from 'react';
import { renderToString } from 'react-dom/server';
import { beforeEach, expect, it, vi } from 'vitest';
import type { SessionEvent } from '../lib/generated/api';

const session = vi.hoisted(() => ({
  updated: false,
  tell: null as ((e: SessionEvent) => void) | null,
  changed: vi.fn(),
}));
vi.mock('../lib/service.tauri', () => ({
  subscribe: async (cb: (e: SessionEvent) => void) => {
    session.tell = cb;
  },
  // The log never comes: only the update may tell React of a change.
  request: (op: string) =>
    op === 'sessionInfo' ? Promise.resolve({ updated: session.updated }) : new Promise(() => {}),
}));
vi.mock('../lib/quit.tauri', () => ({ restart: vi.fn() }));
// A render to text subscribes to no store, so this does.
vi.mock('react', async (original) => ({
  ...(await original<typeof import('react')>()),
  useSyncExternalStore: (read: (changed: () => void) => void, get: () => unknown) => {
    read(session.changed);
    return get();
  },
}));

beforeEach(() => {
  vi.resetModules();
  session.changed.mockClear();
});

it.each<[string, boolean, SessionEvent[]]>([
  ['before the window opened', true, []],
  ['while it is open', false, [{ event: 'updated', path: '/usr/bin/maleficium' }]],
])('the banner shows once Maleficium was updated %s', async (_, updated, events) => {
  session.updated = false;
  const { default: UpdateBanner } = await import('../components/UpdateBanner');
  const banner = () => renderToString(createElement(UpdateBanner));
  session.updated = updated;
  expect(banner()).not.toContain('updated.');
  await new Promise((resolve) => setTimeout(resolve));
  if (!updated) expect(banner()).not.toContain('updated.');
  events.forEach((e) => session.tell?.(e));
  expect(session.changed).toHaveBeenCalledOnce();
  expect(banner()).toContain('Maleficium was updated.');
  expect(banner()).toContain('Restart');
});
