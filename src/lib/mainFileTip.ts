import { relOf, type ProjectFile } from './projectFile';

/** The editor header's tooltip for the main-file chip: says where the pick came from. */
export function mainFileTip(file: ProjectFile | null, source: string): string {
  if (!file) return 'No main file detected';
  const mainFile = relOf(file);
  switch (source) {
    case 'config':
      return `Main file (your choice): ${mainFile}`;
    case 'magic':
      return `Main file (from %!TEX root): ${mainFile}`;
    case 'scan':
      return `Main file (auto-detected): ${mainFile}`;
    case 'single':
      return `Main file (only .tex file): ${mainFile}`;
    default:
      return `Main file: ${mainFile}`;
  }
}
