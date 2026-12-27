// fs-provider.tauri.ts — desktop implementation of the filesystem seam.
//
// Every file goes to the service, which confines it to its project.

import { projectPath } from './fs-provider';
import type { DirEntry, FileStat, FsProvider } from './fs-provider';
import { blob, request } from './service.tauri';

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
