import { useCallback, useState, type RefObject } from 'react';
import type { EditorViewportHandle } from '../components/EditorViewport';
import { hoverText } from '../lib/definition.view';
import type { Hit, ProjectMacro } from '../lib/generated/index';
import type { EditorPlace } from '../lib/project-index';
import { fileIn, partsOf, relOf, type ProjectFile } from '../lib/projectFile';
import { request } from '../lib/service.tauri';
import { tell } from '../lib/tell';
import { workspace } from '../lib/workspace';
import { useWorkspace } from './useWorkspace';

/** What the editor asks of the project index: hover text, Ctrl+click, macros. */
export interface DefinitionBridge {
  hover: (place: EditorPlace) => Promise<string | null>;
  go: (place: EditorPlace) => void;
  /** The project's macros, for the math preview. */
  macros: () => Promise<ProjectMacro[]>;
}

/** A range to select in the editor once `path` is the active file. */
interface EditorReveal {
  path: ProjectFile;
  line: number;
  col: number;
  len: number;
  key: number;
}

// Taking the user to a place in the project: go to definition (F12 /
// Ctrl+click) and its hover over the project index, the file finder,
// search hits, and a compile's problems. Files switch through `select`.
export function useNavigation({
  mainFile,
  syncOverlays,
  select,
  viewportRef,
}: {
  /** The main file (resolves \input chains for lookups). */
  mainFile: ProjectFile | null;
  /** Gives the index the unsaved buffers as they are now. */
  syncOverlays: () => Promise<void>;
  /** Switch the editor to a file. */
  select: (path: ProjectFile) => Promise<void>;
  viewportRef: RefObject<EditorViewportHandle | null>;
}) {
  const projectId = useWorkspace((s) => s.project?.rootId ?? null);
  const [reveal, setReveal] = useState<EditorReveal | null>(null);
  /** Open `path` (unless active) and select line:col+len there. */
  const revealAt = useCallback(
    async (path: ProjectFile, line: number, col = 0, len = 0) => {
      if (path !== workspace.get().active?.path) await select(path);
      setReveal({ path, line, col, len, key: Date.now() });
    },
    [select],
  );

  const lookupAt = useCallback(
    async (place: EditorPlace) => {
      const active = workspace.get().active?.path;
      if (!active) return null;
      await syncOverlays();
      const mainRel = mainFile && relOf(mainFile);
      return request('definitionAt', { ...partsOf(active), ...place, mainRel });
    },
    [mainFile, syncOverlays],
  );
  const goToDefinitionAt = useCallback(
    async (place: EditorPlace) => {
      if (!projectId) return;
      const l = await lookupAt(place).catch(() => null);
      if (!l) {
        tell('There is no definition to go to here');
        return;
      }
      const found = l.definitions.length;
      const d = l.definitions[0];
      if (!d) {
        tell(hoverText(l) ?? `${l.ref.key} is built in or from a package`);
        return;
      }
      await revealAt(fileIn(projectId, d.rel), d.line);
      if (found > 1) tell(`${l.ref.key} has ${found} definitions, and this is the first`);
    },
    [projectId, lookupAt, revealAt],
  );
  // The editor's definition bridge (hover, Ctrl+click, macro completion).
  const definition: DefinitionBridge = {
    hover: (place) =>
      lookupAt(place).then(
        (l) => (l ? hoverText(l) : null),
        () => null,
      ),
    go: (place) => void goToDefinitionAt(place),
    macros: () => (projectId ? request('macros', { rootId: projectId }) : Promise.resolve([])),
  };
  /** F12 / the menu: go to the definition under the caret. */
  const goToDefinition = () => {
    const at = viewportRef.current?.caretAt();
    if (at) void goToDefinitionAt(at);
  };

  const findFiles = useCallback(
    (query: string) =>
      projectId
        ? request('searchFiles', { rootId: projectId, name: query, max: null })
        : Promise.resolve([]),
    [projectId],
  );
  const rankNames = useCallback(
    (query: string, items: string[]) => request('fuzzyRank', { query, items, max: null }),
    [],
  );
  const openFileRel = useCallback(
    (rel: string) => {
      if (projectId) void select(fileIn(projectId, rel));
    },
    [projectId, select],
  );
  const openHit = useCallback(
    (rel: string, hit: Hit) => {
      if (projectId) void revealAt(fileIn(projectId, rel), hit.line, hit.col, hit.len);
    },
    [projectId, revealAt],
  );
  const openFinding = useCallback(
    (path: ProjectFile, line: number) => void revealAt(path, line),
    [revealAt],
  );

  return {
    reveal,
    definition,
    goToDefinition,
    findFiles,
    rankNames,
    openFileRel,
    openHit,
    openFinding,
  };
}
