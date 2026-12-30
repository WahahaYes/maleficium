// tell.ts — what only the window knows went wrong, or needs a look.

import { request } from './service.tauri';
import { workspace } from './workspace';

/** Put `message`, a sentence, in the log, about the open project. It comes back as a notice. */
export function tell(message: string): void {
  const rootId = workspace.get().project?.rootId ?? null;
  void request('problemReport', { rootId, message }).catch(() => {});
}
