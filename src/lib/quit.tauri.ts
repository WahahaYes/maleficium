// quit.tauri.ts — closing the window, which quits the app or restarts it.

import { invoke } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { message } from '@tauri-apps/plugin-dialog';
import { errorText } from './errorText';
import { workspace } from './workspace';

const QUIT = 'Quit Without Saving';
/** How long the saves may take before the user is asked. */
export const SAVES_MS = 10_000;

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

/** Why each file could not be saved, or that the saves take too long. */
function failuresOf(saves: Promise<string[]>): Promise<string[]> {
  let timer: ReturnType<typeof setTimeout>;
  const late = new Promise<string[]>((resolve) => {
    timer = setTimeout(() => resolve(['The open files are still being saved.']), SAVES_MS);
  });
  return Promise.race([saves, late])
    .catch((e) => ['save failed: ' + errorText(e)])
    .finally(() => clearTimeout(timer));
}

/** The app starts again once the window has closed. */
let restarting = false;

/** Restart the app: the window closes as for a quit, and stays when it would. */
export async function restart(): Promise<void> {
  restarting = true;
  try {
    await getCurrentWindow().close();
  } catch (e) {
    restarting = false;
    workspace.setStatus('could not restart: ' + errorText(e));
  }
}

/**
 * Have a request to close the window run `saveAll` first, which returns why
 * each file it could not save could not. The window then closes, or stays when
 * a file was not saved and the user does not quit anyway.
 */
export function saveBeforeQuit(saveAll: () => Promise<string[]>): void {
  let closing = false;
  void getCurrentWindow().onCloseRequested(async (event) => {
    // The app asks by itself when it hears nothing.
    void invoke('close_heard');
    if (closing) {
      event.preventDefault();
      return;
    }
    closing = true;
    try {
      const failures = await failuresOf(saveAll());
      if (failures.length > 0 && !(await quitAnyway(failures))) event.preventDefault();
      else if (restarting) await invoke('restart');
    } finally {
      closing = false;
      restarting = false;
    }
  });
}
