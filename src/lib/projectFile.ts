// projectFile.ts — the one name of a file: the project it is in, and its path there.
//
// Files compare as text. A name comes from the service, which spells it as the
// disk does, or was just made by the user. A rename outside the app may leave an
// open file with its earlier letter case (see `touched`).

declare const named: unique symbol;

/** A file or folder of a project, as `<rootId>/<rel>`; `rel` is '' for the project's own folder. */
export type ProjectFile = string & { readonly [named]: true };

/** `rel` is `/`-separated, under the project `rootId`. */
export function fileIn(rootId: string, rel: string): ProjectFile {
  return `${rootId}/${rel}` as ProjectFile;
}

/** What a service call names the file by. */
export function partsOf(file: ProjectFile): { rootId: string; rel: string } {
  const cut = file.indexOf('/');
  return { rootId: file.slice(0, cut), rel: file.slice(cut + 1) };
}

/** The part to show. */
export function relOf(file: ProjectFile): string {
  return partsOf(file).rel;
}

/** What a service call names a main file by. */
export function mainOf(file: ProjectFile): { rootId: string; mainRel: string } {
  const { rootId, rel } = partsOf(file);
  return { rootId, mainRel: rel };
}

/** What `rel` names in the folder `dir`. */
export function inFolder(dir: ProjectFile, rel: string): ProjectFile {
  const { rootId, rel: at } = partsOf(dir);
  return fileIn(rootId, at ? `${at}/${rel}` : rel);
}
