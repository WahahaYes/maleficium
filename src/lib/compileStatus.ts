// compileStatus.ts — what the status bar says of a compile that runs.

import type { JobInfo } from './generated/api';
import { amount } from './texFiles';

/** What the compile `job` does, and since when, in milliseconds since 1970. */
export function doingOf({ state, main }: JobInfo): { doing: string; since?: number } {
  switch (state.type) {
    case 'waiting':
      return { doing: 'waiting for another compile to end' };
    case 'installing': {
      if (state.step === 'waiting')
        return { doing: 'waiting for another install or removal of the TeX files' };
      const step = { download: 'downloading', check: 'checking', unpack: 'unpacking' }[state.step];
      return { doing: `${step} the TeX files: ${amount(state.done)} of ${amount(state.total)}` };
    }
    case 'running':
      return { doing: state.doing || main, since: state.sinceMs };
    case 'ended':
      return { doing: '' };
  }
}
