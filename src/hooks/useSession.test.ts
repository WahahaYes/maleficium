import { createElement } from 'react';
import { renderToString } from 'react-dom/server';
import { beforeEach, expect, it, vi } from 'vitest';
import type { SessionEvent } from '../lib/generated/api';

const session = vi.hoisted(() => ({
  updated: false,
  tell: null as ((e: SessionEvent) => void) | null,
}));
vi.mock('../lib/service.tauri', () => ({
  subscribe: async (cb: (e: SessionEvent) => void) => {
    session.tell = cb;
  },
  request: async (op: string) => (op === 'sessionInfo' ? { updated: session.updated } : []),
}));
vi.mock('../lib/quit.tauri', () => ({ restart: vi.fn() }));
// A render to text subscribes to no store, so this does.
vi.mock('react', async (original) => ({
  ...(await original<typeof import('react')>()),
  useSyncExternalStore: (read: (changed: () => void) => void, get: () => unknown) => {
    read(() => {});
    return get();
  },
}));

beforeEach(() => {
  vi.resetModules();
});

it.each<[string, boolean, SessionEvent[]]>([
  ['before the window opened', true, []],
  ['while it is open', false, [{ event: 'updated', path: '/usr/bin/maleficium' }]],
])('the banner shows once Maleficium was updated %s', async (_, updated, events) => {
  session.updated = false;
  const { default: UpdateBanner } = await import('../components/UpdateBanner');
  const banner = () => renderToString(createElement(UpdateBanner));
  session.updated = updated;
  expect(banner()).toBe('');
  await new Promise((resolve) => setTimeout(resolve));
  if (!updated) expect(banner()).toBe('');
  events.forEach((e) => session.tell?.(e));
  expect(banner()).toContain('Maleficium was updated.');
  expect(banner()).toContain('Restart');
});
