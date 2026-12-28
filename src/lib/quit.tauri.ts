// quit.tauri.ts — closing the window, for itself or to quit or restart the app.

import { invoke } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { message } from '@tauri-apps/plugin-dialog';
import { errorText } from './errorText';
import { workspace } from './workspace';

const CLOSE = 'Close Without Saving';
/** How long the saves may take before the user is asked. */
export const SAVES_MS = 10_000;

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

/** Have the app close the window, which may stay, and then quit or restart. */
async function end(how: 'quit' | 'restart'): Promise<void> {
  try {
    await invoke(how);
  } catch (e) {
    workspace.setStatus(`could not ${how}: ${errorText(e)}`);
  }
}

export const quit = () => end('quit');
export const restart = () => end('restart');

/**
 * Have a request to close the window run `saveAll` first, which returns why
 * each file it could not save could not. The window then closes, or stays when
 * a file was not saved and the user does not close it anyway.
 */
export function saveBeforeClose(saveAll: () => Promise<string[]>): void {
  let closing = false;
  void getCurrentWindow().onCloseRequested(async (event) => {
    // The app asks by itself when it hears nothing.
    void invoke('close_heard');
    if (closing) {
      event.preventDefault();
      return;
    }
    closing = true;
    let closes = false;
    try {
      const failures = await failuresOf(saveAll());
      closes = failures.length === 0 || (await closeAnyway(failures));
    } finally {
      closing = false;
      if (!closes) {
        event.preventDefault();
        void invoke('close_kept');
      }
    }
  });
}
