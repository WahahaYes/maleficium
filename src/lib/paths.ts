// paths.ts — path strings: no file contents, and no file system.
//
// A native path arrives in the host's form: `/home/u/p`, or `C:\Users\u\p` and
// `\\server\share`. Its own prefix picks its separator, so these work the same on
// every host. Paths in a project (`projectFile.ts`) always use `/`.

const isWindowsPath = (p: string) => /^(?:[A-Za-z]:[\\/]|\\\\)/.test(p);

/** The last segment (a Unix path never splits on `\`, a legal name char). */
export function baseName(p: string): string {
  return (isWindowsPath(p) ? /[^\\/]*$/ : /[^/]*$/).exec(p)?.[0] ?? '';
}

/** What `name` is in the folder at the native path `dir`. */
export function joinPath(dir: string, name: string): string {
  const sep = isWindowsPath(dir) ? '\\' : '/';
  return dir.endsWith(sep) ? dir + name : dir + sep + name;
}

/** A file name typed by the user, with separators of either form made `_`. */
export function safeName(name: string): string {
  return name.trim().replace(/[\\/]/g, '_');
}

/**
 * `path` with a name that ends in `.ext`, in any letter case: added when it is
 * missing, in place of dots and spaces at the end.
 */
export function withExtension(path: string, ext: string): string {
  const named = path.replace(/[. ]+$/, '');
  return named.toLowerCase().endsWith('.' + ext) ? named : `${named}.${ext}`;
}
