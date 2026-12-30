import { useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import Box from '@mui/material/Box';
import CompileButton from './components/CompileButton';
import LogPanel, { type LogHandle } from './components/LogPanel';
import MenuBar from './components/MenuBar';
import { type EditorViewportHandle } from './components/EditorViewport';
import EditorPane from './components/EditorPane';
import PreviewPane from './components/PreviewPane';
import SideColumn from './components/SideColumn';
import WorkArea from './components/WorkArea';
import { fileIn, mainOf, relOf } from './lib/projectFile';
import { mainFileTip } from './lib/mainFileTip';
import { paletteCommands } from './lib/palette';
import type { AppearancePrefs } from './lib/appearance';
import StatusBar from './components/StatusBar';
import Notices from './components/Notices';
import { useAddInteractivePackage } from './hooks/useAddInteractivePackage';
import { openFile, undoDelete } from './lib/files';
import { activeBuffer, activeText, workspace, type WorkspaceState } from './lib/workspace';
import { useWorkspace } from './hooks/useWorkspace';
import { requestZoom } from './lib/preview-bus';
import { request } from './lib/service.tauri';
import { useExport } from './hooks/useExport';
import { buildMenus, runCommand, type MenuContext } from './lib/commands';
import { quit } from './lib/quit.tauri';
import type { ActionGroups } from './lib/actionGroups';
import { useProjectReplace } from './hooks/useProjectReplace';
import { useMainFile } from './hooks/useMainFile';
import { useSaveFile } from './hooks/useSaveFile';
import { useGlobalKeymap } from './hooks/useGlobalKeymap';
import { useShellLayout } from './hooks/useShellLayout';
import { closeBuffer } from './hooks/useBufferManager';
import { useCompile } from './hooks/useCompile';
import AppDialogs from './components/AppDialogs';
import { useDialogs } from './hooks/useDialogs';
import { useNavigation } from './hooks/useNavigation';
import { useOutline } from './hooks/useOutline';
import { usePreviewDoc } from './hooks/usePreviewDoc';
import { useProjectTree } from './hooks/useProjectTree';
import { useRevisionHistory } from './hooks/useRevisionHistory';
import { useBufferSync } from './hooks/useBufferSync';
import { useSynctex } from './hooks/useSynctex';
import { useTexFiles } from './hooks/useTexFiles';
import { useViewReport } from './hooks/useViewReport';

const wholeWorkspace = (s: WorkspaceState) => s;

export default function App({
  themeMode,
  onThemeMode,
  prefs,
  onPrefs,
}: {
  themeMode: 'dark' | 'light';
  onThemeMode: (m: 'dark' | 'light') => void;
  prefs: AppearancePrefs;
  onPrefs: (p: AppearancePrefs) => void;
}) {
  const shell = useShellLayout();
  // What is open lives in the workspace store; App reads it here for rendering.
  const ws = useWorkspace(wholeWorkspace);
  const { buffers } = ws;
  const fileName = ws.active?.path ?? null;
  // Non-text selection (image/pdf/binary): rich preview, never the editor.
  const previewFile = ws.active?.kind === 'preview' ? ws.active.path : null;
  const largeFile = ws.active?.kind === 'large' ? ws.active.path : null;
  const tex = activeText(ws);
  const root = ws.project?.root ?? null;
  const projectId = ws.project?.rootId ?? null;
  const rootDir = projectId === null ? null : fileIn(projectId, '');
  const { deleted } = ws.tree;

  // Viewport bridge assigned via viewportRef prop. Without it
  // selectAll/expand/shrink/goToLine no-op.
  const viewportRef = useRef<EditorViewportHandle | null>(null);

  // Revision history: app-local.
  const history = useRevisionHistory();

  const syncOverlays = useBufferSync(projectId, buffers);
  const reportView = useViewReport(ws.active?.fellBack ? null : fileName);

  const { mainFile, mainSource, mainCandidates, chooseMain } = useMainFile();

  const { logCollapsed } = shell;
  const logRef = useRef<LogHandle>(null);
  const showInLog = (seq: number) => {
    // A collapsed log has no list to scroll.
    flushSync(shell.openLog);
    logRef.current?.show(seq);
  };
  const {
    view,
    compileOnView,
    mainCompiling,
    compile,
    cancel,
    autoCompile,
    setAutoCompile,
    compileOpened,
    handleCompileFile,
  } = useCompile({ mainFile, syncOverlays, reportView });
  const save = useSaveFile();
  const compiling = compileOnView !== undefined;
  const texFiles = useTexFiles({
    canCompile: mainFile !== null,
    compiling: mainCompiling,
    compile,
  });
  const previewDoc = usePreviewDoc(view);
  const source = previewDoc?.source ?? null;
  const projects = useProjectTree({ compileOpened, syncOverlays });
  const addPackage = useAddInteractivePackage({ compile });
  const dialogs = useDialogs();
  // Project search replaces the tree + outline in the side column while open.
  const [searchOpen, setSearchOpen] = useState(false);
  const [searchFocus, setSearchFocus] = useState(0);
  const nav = useNavigation({
    mainFile,
    syncOverlays,
    viewportRef,
  });
  const { lastReplace, runSearch, runPreview, runApply, undoReplace } = useProjectReplace({
    mainFile,
    syncOverlays,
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
    source,
    compiling,
    viewportRef,
  });
  const outline = useOutline(tex, fileName, syncOverlays);

  // ---- Command registry binding ----
  // Menus, icon buttons, and chords invoke these actions.
  const exporter = useExport({
    pdf: source,
    project: ws.project,
  });
  const menuCtx: MenuContext = {
    hasProject: root != null,
    hasDocument: fileName != null,
    hasTex: fileName?.endsWith('.tex') ?? false,
    hasMain: mainFile !== null,
    dirty: fileName != null && !!buffers.get(fileName)?.dirty,
    compiling,
    autoCompile,
    pdfOpen: source !== null,
    // The editor is mounted exactly while a text document shows.
    editorReady: ws.active?.kind === 'text',
    treeVisible: shell.treeVisible,
    previewVisible: shell.previewVisible,
    logCollapsed,
    outlineVisible: shell.outlineVisible,
    undoDelete: deleted[0]?.rel ?? null,
    canUndoReplace: lastReplace != null,
    theme: themeMode,
    recentProjects: projects.recents,
  };
  const actionGroups: ActionGroups = {
    app: { quit },
    active: { path: fileName, root: rootDir },
    shell,
    appearance: { setTheme: onThemeMode },
    project: {
      ...projects,
      findInProject: () => {
        shell.setTreeVisible(true);
        setSearchOpen(true);
        setSearchFocus((k) => k + 1);
      },
      undoReplace,
    },
    files: {
      // The log says why it was refused.
      clean: () => mainFile && request('outputsClean', mainOf(mainFile)).catch(() => {}),
      save,
      setMain: chooseMain,
      openHistory: history.openHistory,
    },
    editor: {
      viewport: viewportRef,
      goToDefinition: nav.goToDefinition,
    },
    compile: {
      compile,
      cancel,
      handleCompileFile,
      autoCompile,
      setAutoCompile,
      forwardSync: handleForwardSync,
      zoom: requestZoom,
    },
    texFiles,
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
  useGlobalKeymap({ menuAction: runMenuCommand, select: (path) => void openFile(path) });

  return (
    <Box sx={{ display: 'flex', flexDirection: 'column', height: '100vh' }}>
      <MenuBar
        sections={menuSections}
        status={
          <CompileButton
            mainRel={mainFile && relOf(mainFile)}
            compiling={compiling ? (view ? relOf(view) : 'the compile') : null}
            onCompile={() => runMenuCommand('tools.compile')}
            onCancel={() => runMenuCommand('tools.cancel')}
          />
        }
      />
      <WorkArea
        shell={shell}
        side={
          <SideColumn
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
            tree={
              rootDir && {
                root: rootDir,
                mainFile,
                onSetMain: (file) => void openFile(file).then(() => chooseMain(file)),
                onCompileFile: (file) => void handleCompileFile(file),
                onName: dialogs.name,
              }
            }
            outlineVisible={shell.outlineVisible}
            outline={{ entries: outline.entries, onJump: setCurrentLine }}
            width={shell.layout.sideWidth}
            onOpenProject={() => runMenuCommand('file.open-project')}
            onNewFromTemplate={() => runMenuCommand('file.new-from-template')}
            onWelcome={() => runMenuCommand('help.welcome')}
            recents={projects.recents}
            onOpenRecent={(r) => void projects.openRoot(r)}
          />
        }
        editor={
          <EditorPane
            fileName={fileName}
            dirty={menuCtx.dirty}
            noDocumentHint={noDocumentHint}
            mainTip={mainFileTip(mainFile, mainSource)}
            mainFile={mainFile}
            mainCandidates={mainCandidates}
            onPickMain={(c) => void chooseMain(c)}
            tabs={{
              buffers,
              onSelect: (p) => {
                void openFile(p);
              },
              onClose: (p) => {
                void closeBuffer(p);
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
              buffer: activeBuffer(ws),
              fontSize: prefs.editorSize,
              definition: nav.definition,
            }}
          />
        }
        preview={
          <PreviewPane
            projectId={projectId}
            source={source}
            canCompile={mainFile !== null}
            pdfPath={previewDoc?.pdfPath ?? null}
            pageNumber={pageNumber}
            onPage={setPageNumber}
            onSync={handleForwardSync}
            onInverse={(page, x, y) => {
              void handleInverseSync(page, x, y);
            }}
            syncDisabled={compiling}
            onHide={shell.togglePreview}
            onOpenInBrowser={() => runMenuCommand('file.preview-in-browser')}
          />
        }
      />
      <Notices root={projectId} onShow={showInLog} onUndo={(token) => void undoDelete(token)} />
      <LogPanel
        ref={logRef}
        root={projectId}
        height={shell.layout.logHeight}
        onDrag={shell.dragLog}
        onKeyResize={shell.nudgeLog}
        collapsed={logCollapsed}
        onToggleCollapse={shell.toggleLog}
        onJump={nav.openFinding}
        onAddPackage={addPackage}
      />
      <StatusBar
        mainFile={mainFile && relOf(mainFile)}
        deletedCount={deleted.length}
        compile={compileOnView}
        root={projectId}
        view={view && relOf(view)}
        onShow={showInLog}
        run={exporter.run}
        onCancelExport={() => void exporter.cancelExport()}
      />
      <AppDialogs
        dialogs={dialogs}
        caret={{
          line: () => viewportRef.current?.caretLine() ?? 1,
          goToLine: (n) => viewportRef.current?.goToLine(n),
        }}
        palette={{
          findFiles: nav.findFiles,
          rank: nav.rankNames,
          commands: paletteCommands(menuSections, ['file.quick-open', 'view.command-palette']),
          onOpenFile: nav.openFileRel,
        }}
        settings={{ prefs, onPrefs }}
        history={history}
        texFiles={texFiles}
        templates={{ openRoot: projects.openRoot }}
      />
    </Box>
  );
}
