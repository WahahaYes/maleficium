import { useCallback, useState, type RefObject } from 'react';
import type { EditorViewportHandle } from '../components/EditorViewport';
import { hoverText } from '../lib/definition.view';
import { emit } from '../lib/events';
import type { Hit } from '../lib/generated/index';
import { joinPath } from '../lib/paths';
import { projectIndex, type EditorPlace, type ProjectMacro } from '../lib/project-index';
import { relInProject, workspace } from '../lib/workspace';
import { useWorkspace } from './useWorkspace';

/** What the editor asks of the project index: hover text, Ctrl+click, macros. */
export interface DefinitionBridge {
  hover: (place: EditorPlace) => Promise<string | null>;
  go: (place: EditorPlace) => void;
  /** The project's macros, for the math preview. */
  macros: () => Promise<ProjectMacro[]>;
}

/** A range to select in the editor once `path` is the active file. */
export interface EditorReveal {
  path: string;
  line: number;
  col: number;
  len: number;
  key: number;
}

// Taking the user to a place in the project: go to definition (F12 /
// Ctrl+click) and its hover over the project index, the file finder,
// search hits, and pre-compile findings. Files switch through `select`.
export function useNavigation({
  mainRel,
  select,
  viewportRef,
}: {
  /** The main file, project-relative (resolves \input chains for lookups). */
  mainRel: string | null;
  /** Switch the editor to a file. */
  select: (path: string) => Promise<void>;
  viewportRef: RefObject<EditorViewportHandle | null>;
}) {
  const root = useWorkspace((s) => s.project?.root ?? null);
  const projectId = useWorkspace((s) => s.project?.rootId ?? null);
  const [reveal, setReveal] = useState<EditorReveal | null>(null);
  /** Open `abs` (unless active) and select line:col+len there. */
  const revealAt = useCallback(
    async (abs: string, line: number, col = 0, len = 0) => {
      if (abs !== workspace.get().active?.path) await select(abs);
      setReveal({ path: abs, line, col, len, key: Date.now() });
    },
    [select],
  );

  const lookupAt = useCallback(
    async (place: EditorPlace) => {
      const active = workspace.get().active?.path;
      const rel = active ? relInProject(workspace.get(), active) : null;
      if (!projectId || rel === null) return null;
      return projectIndex().definitionAt(projectId, rel, place, mainRel);
    },
    [projectId, mainRel],
  );
  const goToDefinitionAt = useCallback(
    async (place: EditorPlace) => {
      if (!root) return;
      const l = await lookupAt(place).catch(() => null);
      if (!l) {
        workspace.setStatus('nothing to go to here');
        return;
      }
      const found = l.definitions.length;
      // A macro with no project definition is built in, not an error.
      const builtin = found === 0 && l.ref.kind === 'macro';
      emit({
        scope: 'app',
        kind: found > 0 || builtin ? 'info' : 'warn',
        actor: 'user',
        message:
          found > 0
            ? `definition of ${l.ref.key}`
            : builtin
              ? `${l.ref.key} is built in or from a package`
              : `no definition for ${l.ref.key}`,
        event: { action: 'nav.definition', kind: l.ref.kind, key: l.ref.key, found },
      });
      const d = l.definitions[0];
      if (!d) {
        workspace.setStatus(hoverText(l) ?? `${l.ref.key} is built in or from a package`);
        return;
      }
      await revealAt(joinPath(root, d.rel), d.line);
      if (found > 1)
        workspace.setStatus(`${l.ref.key}: ${found} definitions (duplicate) — showing the first`);
    },
    [root, lookupAt, revealAt],
  );
  // The editor's definition bridge (hover, Ctrl+click, macro completion).
  const definition: DefinitionBridge = {
    hover: (place) =>
      lookupAt(place).then(
        (l) => (l ? hoverText(l) : null),
        () => null,
      ),
    go: (place) => void goToDefinitionAt(place),
    macros: () => (projectId ? projectIndex().macros(projectId) : Promise.resolve([])),
  };
  /** F12 / the menu: go to the definition under the caret. */
  const goToDefinition = () => {
    const at = viewportRef.current?.caretAt();
    if (at) void goToDefinitionAt(at);
  };

  const findFiles = useCallback(
    (query: string) =>
      projectId ? projectIndex().findFiles(projectId, query) : Promise.resolve([]),
    [projectId],
  );
  const rankNames = useCallback(
    (query: string, items: string[]) => projectIndex().rank(query, items),
    [],
  );
  const openFileRel = useCallback(
    (rel: string) => {
      if (root) void select(joinPath(root, rel));
    },
    [root, select],
  );
  const openHit = useCallback(
    (rel: string, hit: Hit) => {
      if (root) void revealAt(joinPath(root, rel), hit.line, hit.col, hit.len);
    },
    [root, revealAt],
  );
  const openFinding = useCallback(
    (rootPath: string, rel: string, line: number) => void revealAt(joinPath(rootPath, rel), line),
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
