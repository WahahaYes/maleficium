// dialogs.tauri.ts — the system's dialogs. A picker starts in the user's home
// folder unless it is told where, never in the folder the app was started from.

import { homeDir } from '@tauri-apps/api/path';
import { ask, open, save } from '@tauri-apps/plugin-dialog';
import { joinPath } from './paths';

export { homeDir };

/** Pick a folder, or null. */
export async function pickDirectory(title?: string, start?: string): Promise<string | null> {
  return open({ title, directory: true, defaultPath: start ?? (await homeDir()) });
}

/** Pick where the file that is `name` by default is written, or null. */
export async function pickSaveFile(
  title: string,
  name: string,
  filter: { name: string; extensions: string[] },
): Promise<string | null> {
  return save({ title, defaultPath: joinPath(await homeDir(), name), filters: [filter] });
}

/** Ask with a button named `okLabel` and Cancel: whether the user chose the first. */
export function confirm(title: string, message: string, okLabel: string): Promise<boolean> {
  return ask(message, { title, kind: 'warning', okLabel, cancelLabel: 'Cancel' });
}
