// fs-provider.tauri.ts — desktop implementation of the filesystem seam.
//
// Every file goes to the service, which confines it to its project.

import { homeDir } from '@tauri-apps/api/path';
import {
  ask,
  message as say,
  open as openDialog,
  save as saveDialog,
} from '@tauri-apps/plugin-dialog';
import { projectPath } from './fs-provider';
import type { DialogProvider, DirEntry, FileStat, FsProvider } from './fs-provider';
import { blob, request } from './service.tauri';
import { dialogStart } from './paths';

/** The OS home directory, for dialog starting points outside any project. */
export function homeDirectory(): Promise<string> {
  return homeDir();
}

export const desktopFs: FsProvider = {
  readText: async (path) => request('fileRead', projectPath(path)),
  readBytes: async (path) => blob('fileReadBytes', projectPath(path)),
  writeBytes: async (path, contents) => {
    await request('fileSave', {
      ...projectPath(path),
      text: new TextDecoder('utf-8', { fatal: true }).decode(contents),
      base: null,
    });
  },
  listDir: async (path): Promise<DirEntry[]> => {
    const entries = await request('fileList', projectPath(path));
    return entries.map((e) => ({
      name: e.name,
      isDirectory: e.entryType === 'dir',
    }));
  },
  rename: async (from, to) => {
    const f = projectPath(from);
    const t = projectPath(to);
    if (f.rootId !== t.rootId) throw new Error('rename across the project boundary: ' + from);
    await request('fileRename', { rootId: f.rootId, oldRel: f.rel, newRel: t.rel });
  },
  stat: async (path): Promise<FileStat | null> => {
    const s = await request('fileStat', projectPath(path));
    return s && { size: s.size, isDirectory: s.isDir };
  },
};

export const desktopDialog: DialogProvider = {
  openDirectory: async (opts) => {
    const defaultPath = dialogStart(opts?.defaultPath, await homeDir());
    const picked = await openDialog({ directory: true, multiple: false, ...opts, defaultPath });
    return typeof picked === 'string' ? picked : null;
  },
  saveFile: async (opts) => {
    const defaultPath = dialogStart(opts?.defaultPath, await homeDir());
    const picked = await saveDialog({ ...opts, defaultPath });
    return typeof picked === 'string' ? picked : null;
  },
  confirm: ({ title, message, okLabel }) =>
    ask(message, { title, kind: 'warning', okLabel, cancelLabel: 'Cancel' }),
  refuse: async ({ title, message }) => void (await say(message, { title, kind: 'warning' })),
};
