import { request } from './service.tauri';
import { mainOf, relOf, type ProjectFile } from './projectFile';

/**
 * SyncTeX via the bundled sidecar, by files of one project. The backend derives the pdf from the main file and
 * parses the tool's output. `{ok:false}` means a genuine query failure
 * (no compiled output, missing `.synctex.gz`, refused path).
 */
export type ForwardResult = { ok: boolean; page: number | null; error: string | null };
export type InverseResult = {
  ok: boolean;
  rel: string | null;
  line: number | null;
  error: string | null;
};

/** Forward SyncTeX (editor → PDF): the page of `main` showing `line` of `tex`. */
export async function forward_sync(
  main: ProjectFile,
  tex: ProjectFile,
  line: number,
): Promise<ForwardResult> {
  try {
    const hit = await request('syncForward', {
      ...mainOf(main),
      texRel: relOf(tex),
      line,
    });
    return { ok: true, page: hit.page, error: null };
  } catch (e) {
    return { ok: false, page: null, error: String(e) };
  }
}

/** Inverse SyncTeX (PDF → editor): the root-relative file and line at a point. */
export async function inverse_sync(
  main: ProjectFile,
  page: number,
  x = 0,
  y = 0,
): Promise<InverseResult> {
  try {
    const hit = await request('syncInverse', {
      ...mainOf(main),
      page,
      x,
      y,
    });
    return { ok: true, rel: hit.rel, line: hit.line, error: null };
  } catch (e) {
    return { ok: false, rel: null, line: null, error: String(e) };
  }
}

/**
 * SyncTeX is unavailable without a rendered pdf, and while a compile runs: an
 * answer would describe the document before it.
 */
export function syncAvailable(source: ProjectFile | null, compiling: boolean): boolean {
  return source !== null && !compiling;
}

/**
 * Whether a forward hit should move the preview. Preamble and untagged
 * lines resolve to a rect on the current page: arriving without moving is
 * noise, not navigation.
 */
export function shouldTurnPage(target: number | null, current: number): target is number {
  return target != null && target !== current;
}

/**
 * Whether an inverse hit lands in a different file than the open one.
 * SyncTeX names the owning file in multi-file projects; a null or matching
 * name means reveal the line in the current buffer.
 */
export function isCrossFileHit(
  hitFile: ProjectFile | null,
  openFile: ProjectFile | null,
): hitFile is ProjectFile {
  return hitFile !== null && hitFile !== openFile;
}
