import { useRef, useState } from 'react';
import Box from '@mui/material/Box';
import CompileButton from './components/CompileButton';
import LogPanel from './components/LogPanel';
import MenuBar from './components/MenuBar';
import { baseName, relUnder } from './lib/paths';
import { type EditorViewportHandle } from './components/EditorViewport';
import EditorPane from './components/EditorPane';
import PreviewPane from './components/PreviewPane';
import SideColumn from './components/SideColumn';
import WorkArea from './components/WorkArea';
import { mainFileTip } from './lib/mainFileTip';
import { paletteCommands } from './lib/palette';
import type { AppearancePrefs } from './lib/appearance';
import StatusBar from './components/StatusBar';
import UpdateBanner from './components/UpdateBanner';
import { useExternalChanges } from './hooks/useExternalChanges';
import { useAddInteractivePackage } from './hooks/useAddInteractivePackage';
import { listDir1Level, TreeEntry } from './lib/files';
import {
  activeBuffer,
  activeText,
  relInProject as relInWorkspace,
  workspace,
  type WorkspaceState,
} from './lib/workspace';
import { useWorkspace } from './hooks/useWorkspace';
import { compileLogTitle } from './lib/compile';
import { requestZoom } from './lib/preview-bus';
import { errorText } from './lib/errorText';
import { historyAvailability } from './lib/history.view';
import { useExport } from './hooks/useExport';
import { buildMenus, runCommand, type MenuContext } from './lib/commands';
import { quit } from './lib/quit.tauri';
import type { ActionGroups } from './lib/actionGroups';
import { FileHistory } from './lib/file-history';
import { useProjectReplace } from './hooks/useProjectReplace';
import { useFileSelection } from './hooks/useFileSelection';
import { useMainFile } from './hooks/useMainFile';
import { useSaveFile } from './hooks/useSaveFile';
import { useGlobalKeymap } from './hooks/useGlobalKeymap';
import { useShellLayout } from './hooks/useShellLayout';
import { useBufferManager } from './hooks/useBufferManager';
import { useCompile } from './hooks/useCompile';
import AppDialogs from './components/AppDialogs';
import { useArticleSync } from './hooks/useArticleSync';
import { useDialogs } from './hooks/useDialogs';
import { useNavigation } from './hooks/useNavigation';
import { useOutline } from './hooks/useOutline';
import { usePreviewDoc } from './hooks/usePreviewDoc';
import { useProjectTree } from './hooks/useProjectTree';
import { useFileOps } from './hooks/useFileOps';
import { useRevisionHistory } from './hooks/useRevisionHistory';
import { useBufferSync } from './hooks/useBufferSync';
import { useSynctex } from './hooks/useSynctex';
import { useViewReport } from './hooks/useViewReport';

const wholeWorkspace = (s: WorkspaceState) => s;

/** Project-relative path of a file inside the open project, else null. */
const relInProject = (abs: string | null) => (abs ? relInWorkspace(workspace.get(), abs) : null);

/** One tree level. An unreadable folder lists empty, and says so when a click `asked` for it. */
async function expandDir(dir: string, asked: boolean): Promise<TreeEntry[]> {
  try {
    return await listDir1Level(dir);
  } catch (e) {
    if (asked) workspace.setStatus(`could not list ${dir}: ${errorText(e, 120)}`);
    return [];
  }
}

export default function App({
  themeMode = 'dark',
  onThemeMode = () => {},
  density = 'comfortable',
  onDensityMode = () => {},
  prefs,
  onPrefs = () => {},
}: {
  themeMode?: 'dark' | 'light';
  onThemeMode?: (m: 'dark' | 'light') => void;
  density?: 'comfortable' | 'compact';
  onDensityMode?: (d: 'comfortable' | 'compact') => void;
  prefs: AppearancePrefs;
  onPrefs?: (p: AppearancePrefs) => void;
}) {
  const shell = useShellLayout();
  // What is open lives in the workspace store; App reads it here for rendering.
  const ws = useWorkspace(wholeWorkspace);
  const { buffers, status: log } = ws;
  const fileName = ws.active?.path ?? null;
  // Non-text selection (image/video/pdf/binary): rich preview, never the editor.
  const previewFile = ws.active?.kind === 'preview' ? ws.active.path : null;
  const largeFile = ws.active?.kind === 'large' ? ws.active.path : null;
  const tex = activeText(ws);
  const root = ws.project?.root ?? null;
  const projectId = ws.project?.rootId ?? null;
  const [tree, setTree] = useState<TreeEntry[]>([]);
  // The tree's open folders, held here so they stay open while the project search replaces it.
  const [openDirs, setOpenDirs] = useState<ReadonlySet<string>>(new Set());
  const [trash] = useState(() => new FileHistory());

  // Viewport bridge assigned via viewportRef prop. Without it
  // selectAll/expand/shrink/goToLine no-op.
  const viewportRef = useRef<EditorViewportHandle | null>(null);
  const { handleCloseBuffer, handleCloseOthers, handleCloseAll } = useBufferManager();
  const { conflicts, checkExternal, resolveExternal } = useExternalChanges();

  // Revision history: app-local, keyed by the backend-minted project id.
  const history = useRevisionHistory();

  const syncOverlays = useBufferSync(projectId, buffers, relInProject);
  useViewReport(projectId, relInProject(fileName));

  const {
    mainFile,
    mainDoc,
    mainSource,
    mainCandidates,
    clearMain,
    resolveMain,
    refreshMain,
    chooseMain,
  } = useMainFile();
  const handleSelect = useFileSelection({
    refreshRevisionCount: history.refreshRevisionCount,
    resolveMain,
  });
  // Tree-driven main association (double-click / context menu on a .tex row).
  const selectAndSetMain = async (path: string) => {
    await handleSelect(path);
    await chooseMain(path);
  };

  // Repo-relative for display (absolute kept in tooltips); plain language.
  const relOf = (abs: string | null): string | null => {
    if (!abs) return null;
    return (root ? relUnder(root, abs) : null) ?? abs;
  };

  const { logCollapsed } = shell;
  const {
    compile,
    cancel,
    compilePhase,
    outcome,
    compileTimer,
    compiled,
    built,
    progress,
    autoCompile,
    setAutoCompile,
    compileAfterSave,
    warmCompile,
    handleCompileFile,
    precheck,
    precheckOpen,
    openPrecheck,
    closePrecheck,
    precheckPopup,
    setPrecheckPopup,
  } = useCompile({ mainFile, mainDoc, syncOverlays });
  const save = useSaveFile({
    refreshRevisionCount: history.refreshRevisionCount,
    compileAfterSave,
  });
  const previewDoc = usePreviewDoc(projectId, built, mainDoc);
  const pdfUrl = previewDoc?.pdfUrl ?? null;
  const { reloadTree, listFiles, openRoot, open, openWelcome, recentProjects, setRecentProjects } =
    useProjectTree({
      setTree,
      checkExternal,
      trash,
      resolveMain,
      refreshMain,
      clearMainFile: clearMain,
      handleSelect,
      warmCompile,
      closeAll: handleCloseAll,
      syncOverlays,
    });
  const addPackage = useAddInteractivePackage({ compile: () => compile(), reloadTree });

  const { handleCreate, handleRename, handleDelete, handleClean, handleUndo } = useFileOps({
    mainFile,
    trash,
    reloadTree,
    handleSelect,
  });
  const dialogs = useDialogs();
  // Project search replaces the tree + outline in the side column while open.
  const [searchOpen, setSearchOpen] = useState(false);
  const [searchFocus, setSearchFocus] = useState(0);
  const nav = useNavigation({
    mainRel: mainFile ? relInProject(mainFile) : null,
    select: handleSelect,
    viewportRef,
  });
  const { lastReplace, runSearch, runPreview, runApply, undoReplace } = useProjectReplace({
    mainFile,
    syncOverlays,
    checkExternal,
  });
  const {
    currentLine,
    setCurrentLine,
    synctexFlash,
    pageNumber,
    setPageNumber,
    handleForwardSync,
    forwardSyncLine,
    handleInverseSync,
  } = useSynctex({
    pdfUrl,
    source: previewDoc?.source ?? null,
    compilePhase,
    select: handleSelect,
    viewportRef,
  });
  const outline = useOutline(tex, fileName);

  // ---- Command registry binding ----
  // Menus, icon buttons, and chords invoke these actions. Rename uses the
  // same project-file predicate the registry gates on.
  const isProjectFile = (p: string | null) =>
    root != null && p != null && relUnder(root, p) !== null;
  const workingLabel = (() => {
    const t = mainFile ?? fileName;
    if (!t) return '';
    const base = baseName(t) || t;
    return relOf(t) === t ? base : `${relOf(t)}`;
  })();
  const exporter = useExport({
    pdf: previewDoc?.source ?? null,
    project: root && projectId ? { rootId: projectId, path: root } : null,
  });
  const menuCtx: MenuContext = {
    hasProject: root != null,
    hasDocument: fileName != null,
    isProjectFile: isProjectFile(fileName),
    dirty: fileName != null && !!buffers.get(fileName)?.dirty,
    compiling: compilePhase === 'compiling',
    autoCompile,
    precheckCount: precheck?.findings.length ?? 0,
    pdfOpen: pdfUrl != null,
    // The editor is mounted exactly while a text document shows.
    editorReady: ws.active?.kind === 'text',
    view: shell.view,
    preset: shell.preset,
    logCollapsed,
    outlineVisible: shell.outlineVisible,
    // Selection submenus navigate sections only.
    outlineLines: outline.sections,
    outlinePicks: outline.picks,
    canUndoDelete: trash.size > 0,
    canUndoReplace: lastReplace != null,
    historyAvailable:
      historyAvailability({
        hasProject: root != null,
        relPath: relInProject(fileName),
        storeReady: projectId != null,
      }) === 'ready',
    reloadPending: conflicts.length > 0,
    theme: themeMode,
    density,
    recentProjects,
  };
  const actionGroups: ActionGroups = {
    app: { quit },
    active: { path: fileName, inProject: isProjectFile(fileName), root },
    shell,
    appearance: { setTheme: onThemeMode, setDensity: onDensityMode },
    project: {
      open,
      openRoot,
      openWelcome,
      setRecentProjects,
      findInProject: () => {
        shell.setTreeVisible(true);
        setSearchOpen(true);
        setSearchFocus((k) => k + 1);
      },
      undoReplace,
    },
    files: {
      handleCreate,
      handleDelete,
      handleClean,
      handleUndo,
      closeBuffer: handleCloseBuffer,
      save,
      setMain: chooseMain,
      resolveExternal,
      openHistory: history.openHistory,
    },
    editor: {
      viewport: viewportRef,
      goToDefinition: nav.goToDefinition,
      pickSection: setCurrentLine,
      togglePick: outline.togglePick,
    },
    compile: {
      compile,
      cancel,
      handleCompileFile,
      openPrecheck,
      autoCompile,
      setAutoCompile,
      forwardSync: handleForwardSync,
      zoom: requestZoom,
    },
    exporter,
    dialogs,
  };
  const menuSections = buildMenus(menuCtx, () => actionGroups);
  // The empty editor's hint names the Go to File chord as the menu shows it.
  // With no project there is no tree to open from: the side column says
  // what to do instead.
  const goToFile = menuSections
    .flatMap((section) => section.commands)
    .find((c) => c.id === 'file.quick-open')?.accelerator;
  const noDocumentHint =
    root == null
      ? null
      : goToFile
        ? `Open a file from the file tree, or press ${goToFile} to go to one.`
        : 'Open a file from the file tree.';
  /** Run a command from the table against this render's state (menus, chords, buttons). */
  const runMenuCommand = (id: string) => runCommand(id, menuCtx, actionGroups);
  useGlobalKeymap({ menuAction: runMenuCommand, select: (path) => void handleSelect(path) });

  const articleSync = useArticleSync({
    mainDoc,
    projectId,
    previewStamp: previewDoc?.stamp ?? null,
    currentLine,
    sections: outline.sections,
  });
  const { article } = articleSync;

  return (
    <Box sx={{ display: 'flex', flexDirection: 'column', height: '100vh' }}>
      <MenuBar
        sections={menuSections}
        status={
          <CompileButton
            targetLabel={workingLabel}
            compiling={compilePhase === 'compiling'}
            onCompile={() => runMenuCommand('tools.compile')}
            onCancel={() => runMenuCommand('tools.cancel')}
          />
        }
      />
      <UpdateBanner />
      <WorkArea
        shell={shell}
        side={
          <SideColumn
            root={root}
            searchOpen={searchOpen}
            search={{
              runSearch,
              onOpenHit: nav.openHit,
              runPreview,
              runApply,
              lastReplace,
              onUndoReplace: () => void undoReplace(),
              onClose: () => setSearchOpen(false),
              focusKey: searchFocus,
            }}
            tree={{
              tree,
              selected: fileName,
              onSelect: handleSelect,
              onDoubleClick: (p) => {
                if (p.endsWith('.tex')) void selectAndSetMain(p);
              },
              onDelete: handleDelete,
              onSetMain: (p) => {
                void selectAndSetMain(p);
              },
              onCompileFile: (p) => {
                void handleCompileFile(p);
              },
              onCreate: handleCreate,
              onRename: handleRename,
              onExpandDir: expandDir,
              listFiles,
              openDirs,
              onOpenDirs: setOpenDirs,
              rootDir: root,
              mainFile,
            }}
            outlineVisible={shell.outlineVisible}
            outline={{ entries: outline.entries, onJump: (line) => setCurrentLine(line) }}
            width={shell.layout.sideWidth}
            onOpenProject={() => runMenuCommand('file.open-project')}
            onNewFromTemplate={() => runMenuCommand('file.new-from-template')}
            onWelcome={() => runMenuCommand('help.welcome')}
            recents={recentProjects}
            onOpenRecent={(r) => void openRoot(r)}
          />
        }
        editor={
          <EditorPane
            fileName={fileName}
            fileLabel={relOf(fileName) ?? ''}
            dirty={menuCtx.dirty}
            noDocumentHint={noDocumentHint}
            mainLabel={relOf(mainFile) ?? '(none)'}
            mainTip={mainFileTip(mainFile, mainSource)}
            mainFile={mainFile}
            mainCandidates={mainCandidates}
            onPickMain={(c) => void chooseMain(c)}
            labelOf={(c) => relOf(c) ?? c}
            tabs={{
              buffers,
              onSelect: (p) => {
                void handleSelect(p);
              },
              onClose: (p) => {
                void handleCloseBuffer(p);
              },
              onCloseOthers: (k) => {
                void handleCloseOthers(k);
              },
              onCloseAll: () => {
                void handleCloseAll();
              },
            }}
            largeFile={largeFile}
            previewFile={previewFile}
            viewport={{
              value: tex,
              onChange: workspace.edit,
              onSave: save,
              line: currentLine,
              flashKey: synctexFlash,
              select: nav.reveal && nav.reveal.path === fileName ? nav.reveal : undefined,
              viewportRef,
              onDoubleClick: forwardSyncLine,
              filePath: fileName ?? undefined,
              buffer: activeBuffer(ws),
              prefs,
              definition: nav.definition,
            }}
          />
        }
        preview={
          <PreviewPane
            projectId={projectId}
            pdfUrl={pdfUrl}
            source={previewDoc?.source ?? null}
            stamp={previewDoc?.stamp ?? ''}
            pageNumber={pageNumber}
            onPage={setPageNumber}
            onSync={handleForwardSync}
            onInverse={(page, x, y) => {
              void handleInverseSync(page, x, y);
            }}
            syncDisabled={compilePhase === 'compiling'}
            compiling={compilePhase === 'compiling'}
            onHide={shell.collapsePreview}
            article={{
              src: article.src,
              loading: article.loading,
              error: article.error,
              triedStamp: article.stamp,
              canLoad: mainDoc != null && pdfUrl != null,
              onLoad: articleSync.loadNow,
              anchor: articleSync.anchor,
            }}
          />
        }
      />
      <LogPanel
        root={projectId}
        rootPath={root}
        height={shell.layout.logHeight}
        onDrag={shell.dragLog}
        onKeyResize={shell.nudgeLog}
        collapsed={logCollapsed}
        onToggleCollapse={shell.toggleLog}
        onJump={nav.openFinding}
        onAddPackage={addPackage}
      />
      <StatusBar
        mainFile={relOf(mainFile)}
        mainFileTitle={mainFile}
        historyCount={trash.size}
        revisionCount={history.revisionCount}
        revisionTitle={`${history.revisionCount} revision${history.revisionCount === 1 ? '' : 's'} of ${
          relInProject(fileName) ?? fileName ?? ''
        } — click to open History`}
        onOpenHistory={() => void history.openHistory()}
        // Another message says nothing of the compile.
        phase={compilePhase === 'compiling' || log === outcome ? compilePhase : 'idle'}
        timer={compileTimer}
        message={compilePhase === 'compiling' ? (progress ?? log) : log}
        messageTitle={compilePhase === 'compiling' ? undefined : compileLogTitle(log, compiled)}
        warnings={precheck?.findings.length ?? 0}
        onOpenWarnings={openPrecheck}
      />
      <AppDialogs
        dialogs={dialogs}
        file={{
          path: fileName,
          rel: relInProject(fileName),
          caretLine: () => viewportRef.current?.caretLine() ?? 1,
          rename: (name) => {
            if (fileName) void handleRename(fileName, name);
          },
          goToLine: (n) => viewportRef.current?.goToLine(n),
        }}
        palette={{
          findFiles: nav.findFiles,
          rank: nav.rankNames,
          commands: paletteCommands(menuSections, ['file.quick-open', 'view.command-palette']),
          onOpenFile: nav.openFileRel,
        }}
        settings={{ prefs, onPrefs, precheckPopup, onPrecheckPopup: setPrecheckPopup }}
        history={history}
        exporter={exporter}
        templates={{ openRoot: (r, main) => openRoot(r, { main }) }}
        conflicts={{
          labels: conflicts.map((c) => relInProject(c) ?? c),
          resolve: (c) => void resolveExternal(c),
        }}
        precheck={{
          findings: precheck,
          open: precheckOpen,
          popup: precheckPopup,
          close: closePrecheck,
          onJump: nav.openFinding,
          onAddPackage: (target) => void addPackage(target),
        }}
      />
    </Box>
  );
}
