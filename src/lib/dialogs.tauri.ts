// dialogs.tauri.ts — the system's dialogs.

import { homeDir } from '@tauri-apps/api/path';
import { ask, message as say, open, save } from '@tauri-apps/plugin-dialog';
import { dialogStart } from './paths';

/** The user's home folder. */
export function homeDirectory(): Promise<string> {
  return homeDir();
}

/** Pick a folder, or null. */
export async function pickDirectory(
  opts: { title?: string; defaultPath?: string } = {},
): Promise<string | null> {
  const defaultPath = dialogStart(opts.defaultPath, await homeDir());
  return open({ ...opts, directory: true, multiple: false, defaultPath });
}

/** Pick where a file is written, or null. */
export async function pickSaveFile(opts: {
  title: string;
  defaultPath: string;
  filters: { name: string; extensions: string[] }[];
}): Promise<string | null> {
  return save({ ...opts, defaultPath: dialogStart(opts.defaultPath, await homeDir()) });
}

/** Ask with a button named `okLabel` and Cancel: whether the user chose the first. */
export function confirm(opts: {
  title: string;
  message: string;
  okLabel: string;
}): Promise<boolean> {
  const { title, message, okLabel } = opts;
  return ask(message, { title, kind: 'warning', okLabel, cancelLabel: 'Cancel' });
}

/** Say why something the user asked for was not done. */
export async function refuse({ title, message }: { title: string; message: string }) {
  await say(message, { title, kind: 'warning' });
}
