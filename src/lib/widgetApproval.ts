// widgetApproval.ts — the Widgets panel's model: the document's custom
// runtimes (packages and html folders) and the project's auto-approval.
//
// The status read goes through the shared operation contract. Review,
// decisions, forgetting a decision and auto-approval are the app's commands
// outside it, so no MCP tool can reach them. The model holds the panel state with injected
// IO; the hook binds it to React and the real commands.

import type {
  RuntimeDecisionParams,
  RuntimeForgetParams,
  RuntimeReview,
  WidgetApprovalStatus,
  WidgetAutoApproveParams,
  WidgetsStatus,
} from './generated/api';
import type { BusEvent } from './generated/events';
import { eventOf } from './events';

export interface WidgetsIo {
  status(rootId: string, mainRel: string): Promise<WidgetsStatus>;
  setAutoApprove(p: WidgetAutoApproveParams): Promise<boolean>;
  reviewRuntime(rootId: string, mainRel: string, runtime: string): Promise<RuntimeReview>;
  decideRuntime(p: RuntimeDecisionParams): Promise<WidgetApprovalStatus>;
  forgetRuntime(p: RuntimeForgetParams): Promise<void>;
}

function msg(e: unknown): string {
  return String(e instanceof Error ? e.message : e).slice(0, 300);
}

/**
 * The notice after a refresh. What the last refresh reported (a read
 * failure, an unreadable store) is replaced by what this one reports, so a
 * failure that has since cleared goes away; an action's refusal is kept.
 */
function readNotices(current: () => string | null) {
  let last: string | null = null;
  return (fresh: string | null): string | null => {
    const shown = current();
    const kept = shown === last ? null : shown;
    last = fresh;
    return fresh ?? kept;
  };
}

export interface RuntimeState {
  status: WidgetsStatus | null;
  loading: boolean;
  /** Last failure to show (a refused decision, an unreadable project). */
  notice: string | null;
  /** Runtime refs with an action in flight. */
  busy: readonly string[];
  /** Loaded reviews by runtime ref. */
  reviews: Readonly<Record<string, RuntimeReview>>;
  /** Decisions this model has settled (approve, revoke, forget, the auto switch); the article reloads when it grows. */
  decided: number;
}

const EMPTY_RUNTIME: RuntimeState = {
  status: null,
  loading: false,
  notice: null,
  busy: [],
  reviews: {},
  decided: 0,
};

/** Panel state for the document's custom runtimes, one entry per ref. */
export function createRuntimeModel(io: WidgetsIo, rootId: string, mainRel: string) {
  let state: RuntimeState = EMPTY_RUNTIME;
  const readNotice = readNotices(() => state.notice);
  const subs = new Set<() => void>();
  const set = (patch: Partial<RuntimeState>) => {
    state = { ...state, ...patch };
    subs.forEach((f) => f());
  };
  const withBusy = async (ref: string, fn: () => Promise<void>) => {
    set({ busy: [...state.busy, ref], notice: null });
    try {
      await fn();
    } finally {
      set({ busy: state.busy.filter((b) => b !== ref) });
    }
  };
  const dropReview = (ref: string) => {
    return Object.fromEntries(Object.entries(state.reviews).filter(([k]) => k !== ref));
  };
  const digestOf = (ref: string): string | null =>
    state.status?.runtimes.find((s) => s.runtime.reference === ref)?.digest ?? null;

  async function refresh(): Promise<void> {
    set({ loading: true });
    try {
      const status = await io.status(rootId, mainRel);
      // A review for a digest the package no longer has would mislead.
      const digests = new Map(status.runtimes.map((s) => [s.runtime.reference, s.digest]));
      const reviews = Object.fromEntries(
        Object.entries(state.reviews).filter(([ref, r]) => digests.get(ref) === r.status.digest),
      );
      set({ status, loading: false, notice: readNotice(status.storeError ?? null), reviews });
    } catch (e) {
      set({ loading: false, notice: readNotice(`Could not read the runtimes: ${msg(e)}`) });
    }
  }

  async function loadReview(ref: string): Promise<void> {
    await withBusy(ref, async () => {
      try {
        const r = await io.reviewRuntime(rootId, mainRel, ref);
        set({ reviews: { ...state.reviews, [ref]: r } });
      } catch (e) {
        set({ notice: `Could not load the source of '${ref}': ${msg(e)}` });
      }
    });
  }

  function hideReview(ref: string): void {
    set({ reviews: dropReview(ref) });
  }

  /** The digest the user last looked at: the loaded review, else the listing. */
  function reviewedDigest(ref: string): string | null {
    return state.reviews[ref]?.status.digest ?? digestOf(ref);
  }

  async function decide(ref: string, decision: 'approved' | 'revoked'): Promise<void> {
    const digest = reviewedDigest(ref);
    if (!digest) return;
    await withBusy(ref, async () => {
      try {
        await io.decideRuntime({ rootId, mainRel, runtime: ref, digest, decision });
        set({ reviews: dropReview(ref), decided: state.decided + 1 });
      } catch (e) {
        // The package moved under the review: show the new state, not the old.
        set({ notice: `Not ${decision}: ${msg(e)}`, reviews: dropReview(ref) });
      }
    });
    await refresh();
  }

  /** Drop the decision on `ref`: it asks again as never approved. */
  async function forget(ref: string): Promise<void> {
    await withBusy(ref, async () => {
      try {
        await io.forgetRuntime({ rootId, runtime: ref });
        set({ reviews: dropReview(ref), decided: state.decided + 1 });
      } catch (e) {
        set({ notice: `Could not forget '${ref}': ${msg(e)}` });
      }
    });
    await refresh();
  }

  async function setAutoApprove(on: boolean): Promise<void> {
    set({ notice: null });
    try {
      await io.setAutoApprove({ rootId, on });
      set({ decided: state.decided + 1 });
    } catch (e) {
      set({ notice: `Could not change auto-approval: ${msg(e)}` });
    }
    await refresh();
  }

  return {
    get: () => state,
    subscribe(cb: () => void) {
      subs.add(cb);
      return () => {
        subs.delete(cb);
      };
    },
    refresh,
    loadReview,
    hideReview,
    approve: (ref: string) => decide(ref, 'approved'),
    revoke: (ref: string) => decide(ref, 'revoked'),
    forget,
    setAutoApprove,
  };
}

export type RuntimeModel = ReturnType<typeof createRuntimeModel>;

/** True when a bus event means the runtime listing is stale: a decision or a forgotten one, the auto-approval switch, or a digest change. */
export function runtimeEventFor(e: BusEvent, rootId: string): boolean {
  for (const a of [
    'runtime.decided',
    'runtime.forgotten',
    'widgets.auto-approve',
    'widget.digest-changed',
  ] as const) {
    const ev = eventOf(e, a);
    if (ev && ev.rootId === rootId) return true;
  }
  return false;
}
