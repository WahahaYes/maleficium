// quit.tauri.ts — closing the window, which quits the app.

import { getCurrentWindow } from '@tauri-apps/api/window';
import { message } from '@tauri-apps/plugin-dialog';
import { errorText } from './errorText';

const QUIT = 'Quit Without Saving';

/** Ask whether to quit and lose the unsaved text. */
async function quitAnyway(failures: string[]): Promise<boolean> {
  const pressed = await message(`${failures.join('\n')}\n\nQuitting now loses the unsaved text.`, {
    title: 'Quit Without Saving?',
    kind: 'warning',
    // Enter presses the first button and Escape the last: both stay.
    buttons: { yes: 'Stay', no: QUIT, cancel: 'Cancel' },
  });
  return pressed === QUIT;
}

/**
 * Have a request to close the window run `saveAll` first, which returns why
 * each file it could not save could not. The window then closes, or stays when
 * a file was not saved and the user does not quit anyway.
 */
export function saveBeforeQuit(saveAll: () => Promise<string[]>): void {
  let closing = false;
  void getCurrentWindow().onCloseRequested(async (event) => {
    if (closing) {
      event.preventDefault();
      return;
    }
    closing = true;
    try {
      const failures = await saveAll().catch((e) => ['save failed: ' + errorText(e)]);
      if (failures.length > 0 && !(await quitAnyway(failures))) event.preventDefault();
    } finally {
      closing = false;
    }
  });
}
