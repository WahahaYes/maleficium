// compileRun.ts — the side channels of one compile run: engine lines and
// the main-thread frame probe. None of it touches React state.

import { emit } from './events';
import type { Actor } from './generated/events';
import type { CompileLine } from './generated/structure';

type Emit = (e: Parameters<typeof emit>[0]) => void;

/**
 * The bus forwarder for one run's engine lines. Fetch lines arrive typed:
 * each becomes `compile.fetch`, so a long first build reads as network-wait,
 * not an engine hang. A failed fetch is reported once per file (the engine
 * retries and repeats itself).
 */
export function lineForwarder(actor: Actor, emitProgress: Emit): (line: CompileLine) => void {
  const failedFetches = new Set<string>();
  return (line) => {
    const sig = line.signal;
    if (sig?.kind === 'phase') {
      emitProgress({
        scope: 'compile',
        kind: 'progress',
        actor,
        message: line.text.slice(0, 300),
        event: { action: 'compile.phase', phase: sig.phase, detail: sig.detail },
      });
    } else if (sig?.kind === 'fetch') {
      if (sig.outcome === 'failed') {
        if (failedFetches.has(sig.file)) return;
        failedFetches.add(sig.file);
      }
      emitProgress({
        scope: 'compile',
        kind: sig.outcome === 'failed' ? 'warn' : 'info',
        actor,
        message: (sig.outcome === 'failed' ? 'could not download ' : 'downloading ') + sig.file,
        event: { action: 'compile.fetch', file: sig.file, outcome: sig.outcome },
      });
    } else
      emit({
        scope: 'compile',
        kind: 'progress',
        actor,
        message: line.text.slice(0, 300),
        event: { action: 'compile.engine-line', stream: line.stream },
      });
  };
}

/** Track the longest gap between animation frames. `stop` returns it in ms. */
export function startFrameProbe(): () => number {
  let maxGap = 0;
  let lastT = performance.now();
  let probing = true;
  const tick = () => {
    if (!probing) return;
    const now = performance.now();
    maxGap = Math.max(maxGap, now - lastT);
    lastT = now;
    requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
  return () => {
    probing = false;
    return Math.round(maxGap);
  };
}
