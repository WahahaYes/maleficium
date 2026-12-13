import { describe, it, expect, beforeEach, vi } from 'vitest';
import {
  getRecentProjects,
  launchTarget,
  touchRecentProject,
  pruneRecentProjects,
  MAX_RECENT_PROJECTS,
} from './recentProjects';
import { setAppStore } from './app-store';
import { localAppStore } from './app-store.web';

setAppStore(localAppStore);

const store: Record<string, string> = {};
vi.stubGlobal('localStorage', {
  getItem: (k: string) => store[k] ?? null,
  setItem: (k: string, v: string) => {
    store[k] = v;
  },
  removeItem: (k: string) => {
    delete store[k];
  },
});

beforeEach(() => {
  for (const k of Object.keys(store)) delete store[k];
});

describe('recent projects store', () => {
  it('starts empty and records opens most-recent-first', () => {
    expect(getRecentProjects()).toEqual([]);
    touchRecentProject('/a/paper');
    touchRecentProject('/b/thesis');
    expect(getRecentProjects()).toEqual(['/b/thesis', '/a/paper']);
  });
  it('re-open moves to front without duplicates', () => {
    touchRecentProject('/a');
    touchRecentProject('/b');
    touchRecentProject('/a');
    expect(getRecentProjects()).toEqual(['/a', '/b']);
  });
  it('caps at MAX and drops junk (relative, blank, non-string)', () => {
    for (let i = 0; i < MAX_RECENT_PROJECTS + 5; i++) touchRecentProject(`/p${i}`);
    const recents = getRecentProjects();
    expect(recents.length).toBe(MAX_RECENT_PROJECTS);
    expect(recents[0]).toBe(`/p${MAX_RECENT_PROJECTS + 4}`);
    touchRecentProject('relative/nope');
    touchRecentProject('   ');
    expect(getRecentProjects()).not.toContain('relative/nope');
  });
  it('keeps Windows roots (drive and UNC)', () => {
    touchRecentProject('C:\\Users\\u\\paper');
    touchRecentProject('\\\\srv\\share\\thesis');
    expect(getRecentProjects()).toEqual(['\\\\srv\\share\\thesis', 'C:\\Users\\u\\paper']);
  });
  it('prunes stale roots by caller predicate', () => {
    touchRecentProject('/gone');
    touchRecentProject('/here');
    expect(pruneRecentProjects((r) => r === '/here')).toEqual(['/here']);
    expect(getRecentProjects()).toEqual(['/here']);
  });
  it('survives corrupt storage', () => {
    store['maleficium.recentProjects.v1'] = '{nope';
    expect(getRecentProjects()).toEqual([]);
  });
});

describe('launch target', () => {
  /** A resolver where only `live` roots resolve, to their canonical form. */
  const resolver = (live: string[]) => async (root: string) =>
    live.includes(root) ? root + '/canon' : null;

  it('opens the welcome project with no recents', async () => {
    expect(await launchTarget([], resolver([]))).toBe('welcome');
  });
  it('opens the welcome project when every recent is stale', async () => {
    expect(await launchTarget(['/gone', '/moved'], resolver([]))).toBe('welcome');
  });
  it('opens the first recent that resolves, at its resolved path', async () => {
    const tried: string[] = [];
    const resolves = async (root: string) => {
      tried.push(root);
      return resolver(['/b', '/c'])(root);
    };
    expect(await launchTarget(['/a', '/b', '/c'], resolves)).toEqual({ open: '/b/canon' });
    expect(tried).toEqual(['/a', '/b']);
  });
});
