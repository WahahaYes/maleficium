// useCompile.ts — the document on view and its compile, whoever asked for it.
//
// The document on view is the project's main file, or the file of Compile This
// File until the main file changes. How its compile goes is read from the session.

import { useEffect, useRef, useState } from 'react';
import { loadSwitch, saveSwitch } from '../lib/prefs';
import { fileIn, relOf, type ProjectFile } from '../lib/projectFile';
import { onWrote, saveOpen } from '../lib/saveOpen';
import { request } from '../lib/service.tauri';
import type { SessionProject } from '../lib/session';
import { needsTexFiles } from '../lib/texFiles';
import { workspace } from '../lib/workspace';
import { useLatest } from './useLatest';
import { useSession } from './useSession';
import { useWorkspace } from './useWorkspace';

/** What the window writes compiles once this long has passed without another write. */
const SAVES_SETTLE_MS = 1000;

const NONE: SessionProject['compiles'] = [];

interface UseCompileDeps {
  mainFile: ProjectFile | null;
  /** Gives the index the unsaved buffers as they are now. */
  syncOverlays: () => Promise<void>;
  /** Tells the session which file shows, by which it picks the main file. */
  reportView: () => Promise<unknown>;
}

export function useCompile({ mainFile, syncOverlays, reportView }: UseCompileDeps) {
  const rootId = useWorkspace((s) => s.project?.rootId ?? '');
  const main = useLatest(mainFile);
  /** The file of Compile This File, and the project and main file it was shown in place of. */
  const [byHand, setByHand] = useState<{
    file: ProjectFile;
    rootId: string;
    main: ProjectFile | null;
  } | null>(null);
  if (byHand && (byHand.rootId !== rootId || byHand.main !== mainFile)) setByHand(null);
  const view = byHand?.file ?? mainFile;
  const compiles = useSession((s) => s.get(rootId)?.compiles ?? NONE);
  const of = (file: ProjectFile | null) =>
    compiles.filter((job) => file !== null && fileIn(rootId, job.main) === file);

  const settling = useRef<ReturnType<typeof setTimeout>>(undefined);

  /**
   * Compile `file`, or with null the main file as it is once the compile
   * starts. `asked` says that the user asked for it: then it downloads the TeX
   * files when they are missing.
   */
  async function start(file: ProjectFile | null, asked: boolean): Promise<void> {
    const { project, buffers } = workspace.get();
    if (!project) return;
    const { rootId } = project;
    // The engine reads from disk. A file that fails to save stays unsaved.
    for (const [path, { dirty }] of buffers) if (dirty) await saveOpen(path).catch(() => {});
    // This compile reads what was written so far.
    clearTimeout(settling.current);
    // The session picks the main file by the view and the index.
    await Promise.allSettled([syncOverlays(), reportView()]);
    try {
      const missing = asked ? null : await needsTexFiles();
      if (missing || rootId !== workspace.get().project?.rootId) return;
      const params = { rootId, mainRel: file && relOf(file) };
      const compiled = fileIn(rootId, (await request('compileStart', params)).mainRel);
      const other = file !== null && compiled !== main.current;
      setByHand(other ? { file: compiled, rootId, main: main.current } : null);
    } catch {
      // Refused: the log says why.
    }
  }

  const [autoCompile, setAutoCompile] = useState(() => loadSwitch('autoCompile'));
  const settled = useLatest((written: string) => {
    if (autoCompile && mainFile && written === rootId) void start(null, false);
  });
  useEffect(() => {
    onWrote((written) => {
      clearTimeout(settling.current);
      settling.current = setTimeout(() => settled.current(written), SAVES_SETTLE_MS);
    });
    return () => {
      onWrote(() => {});
      clearTimeout(settling.current);
    };
  }, [settled]);

  return {
    /** The document on view. */
    view,
    /** Its compile that runs, else the one that waits. */
    compileOnView: of(view)[0],
    mainCompiling: of(mainFile).length > 0,
    compile: () => start(null, true),
    /** Compile the project that was just opened. */
    compileOpened: () => start(null, false),
    handleCompileFile: (file: ProjectFile) => start(file, true),
    /** Stop every compile of the document on view. One that ended meanwhile cannot be stopped. */
    cancel: async () => {
      await Promise.allSettled(of(view).map(({ id }) => request('jobCancel', { job: id })));
    },
    autoCompile,
    setAutoCompile: (on: boolean) => {
      setAutoCompile(on);
      saveSwitch('autoCompile', on);
    },
  };
}
