import { createElement } from 'react';
import { renderToString } from 'react-dom/server';
import { beforeEach, expect, it, vi } from 'vitest';
import type { SessionEvent } from '../lib/generated/api';

const session = vi.hoisted(() => ({
  updated: false,
  refusals: 0,
  tell: null as ((e: SessionEvent) => void) | null,
  changed: vi.fn(),
}));
vi.mock('../lib/service.tauri', () => ({
  subscribe: async (cb: (e: SessionEvent) => void) => {
    if (session.refusals-- > 0) throw new Error('no session yet');
    session.tell = cb;
  },
  // The log never comes: only the update may tell React of a change.
  request: (op: string) =>
    op === 'sessionInfo'
      ? Promise.resolve({ projects: [], updated: session.updated })
      : new Promise(() => {}),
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

it('a subscribe that fails is tried again, and what went unheard is looked at', async () => {
  vi.useFakeTimers();
  session.refusals = 2;
  const { hearsSession, useSession } = await import('./useSession');
  const { workspace } = await import('../lib/workspace');
  workspace.setProject({ root: '/p', rootId: 'p1', watched: true });
  useSession((s) => s);
  await vi.advanceTimersByTimeAsync(0);
  expect(hearsSession()).toBe(false);
  await vi.advanceTimersByTimeAsync(10_000);
  expect(hearsSession()).toBe(true);
  const stamp = { path: '/out/main.pdf', mtimeMs: 1, bytes: 1 };
  session.tell?.({ event: 'outputChanged', rootId: 'p1', main: 'main.tex', stamp });
  const heard = useSession((s) => s.get('p1'));
  expect(heard?.missed).toBe(true);
  expect(heard?.outputs.get('main.tex')).toEqual(stamp);
  vi.useRealTimers();
});
