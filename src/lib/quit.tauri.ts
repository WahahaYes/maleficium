// quit.tauri.ts — closing the window, for itself or to quit or restart the app.

import { invoke } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { message } from '@tauri-apps/plugin-dialog';
import { errorText } from './errorText';
import { tell } from './tell';

const CLOSE = 'Close Without Saving';

/** Ask whether to close the window and lose the unsaved text. */
async function closeAnyway(failures: string[]): Promise<boolean> {
  const pressed = await message(`${failures.join('\n')}\n\nClosing now loses the unsaved text.`, {
    title: 'Close Without Saving?',
    kind: 'warning',
    // Enter presses the first button and Escape the last: both stay.
    buttons: { yes: 'Stay', no: CLOSE, cancel: 'Cancel' },
  });
  return pressed === CLOSE;
}

/** Have the app close the window, which may stay, and then quit or start again. */
const end = (restarts: boolean) =>
  void invoke('quit', { restarts }).catch((e) => tell(`Could not quit: ${errorText(e)}`));

export const quit = () => end(false);
export const restart = () => end(true);

/**
 * Have a request to close the window run `saveAll` first, which returns why
 * each file it could not save could not. The window then closes, or stays when
 * a file was not saved and the user does not close it anyway.
 */
export function saveBeforeClose(saveAll: () => Promise<string[]>): void {
  let closing = false;
  void getCurrentWindow().onCloseRequested(async (event) => {
    // The app itself asks the user about a second request.
    if (closing) {
      event.preventDefault();
      return;
    }
    closing = true;
    const failures = await saveAll().catch((e) => ['save failed: ' + errorText(e)]);
    if (failures.length > 0 && !(await closeAnyway(failures))) {
      closing = false;
      event.preventDefault();
      void invoke('close_kept');
    }
  });
}
