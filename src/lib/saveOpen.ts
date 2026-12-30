// saveOpen.ts — saving open documents, one save of a file at a time.

import { changesDisk } from './buffers';
import { saveFailure, saveTex } from './files';
import { partsOf, type ProjectFile } from './projectFile';
import { workspace } from './workspace';

/** What was last asked for of each file, while it runs or waits. */
const last = new Map<ProjectFile, Promise<unknown>>();

/**
 * Run `work` on the file `path` once what was asked for before has ended,
 * however it ended. Saves, the check for changes on disk and a restore take
 * turns: otherwise a save under way would look like a change from outside.
 * `work` must not wait for another turn on the same file.
 */
export function inTurn<T>(path: ProjectFile, work: () => Promise<T>): Promise<T> {
  const before = last.get(path);
  const turn = (before ? before.then(work, work) : work()).finally(() => {
    if (last.get(path) === turn) last.delete(path);
  });
  last.set(path, turn);
  return turn;
}

let told: (rootId: string) => void = () => {};

/** Have `listener` told of each project in which the window wrote new text. */
export function onWrote(listener: typeof told): void {
  told = listener;
}

/** The window wrote new text to files of the project `rootId`. */
export const wrote = (rootId: string) => told(rootId);

/** The replaces, renames, deletes and restores that run. */
const changes = new Set<Promise<unknown>>();

/** Run `work`, which changes files and then the documents open on them. */
export function changeFiles<T>(work: () => Promise<T>): Promise<T> {
  const change = work().finally(() => changes.delete(change));
  changes.add(change);
  return change;
}

/**
 * Wait until no change runs, however it ended, and return whether one did. Until
 * then an open document may still get new text, or a new name.
 */
export async function changesEnded(): Promise<boolean> {
  if (changes.size === 0) return false;
  while (changes.size > 0) await Promise.allSettled(changes);
  return true;
}

/** Save an open document: the text it holds when its turn comes. */
export function saveOpen(path: ProjectFile): Promise<void> {
  return inTurn(path, async () => {
    const buf = workspace.get().buffers.get(path);
    // Closed or renamed while this waited.
    if (!buf) return;
    await saveTex(path, buf.value, buf.disk);
    workspace.markSaved(path, buf.value);
    // One that wrote what was on disk has nothing to build.
    if (changesDisk(buf, buf.value)) wrote(partsOf(path).rootId);
  });
}

/**
 * Run `work`, which removes or replaces the file `path`, in its turn and once no
 * unsaved text of the file is left: what was typed is saved first, also while
 * this waited. Rejects without running it when that cannot be saved.
 */
export async function onceSaved<T>(path: ProjectFile, work: () => Promise<T>): Promise<T> {
  const unsaved = () => workspace.get().buffers.get(path)?.dirty;
  for (;;) {
    try {
      if (unsaved()) await saveOpen(path);
    } catch (e) {
      throw saveFailure(path, e);
    }
    const done = await inTurn(path, async () => (unsaved() ? null : { result: await work() }));
    if (done) return done.result;
  }
}
