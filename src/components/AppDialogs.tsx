import type { ComponentProps } from 'react';
import type { Dialogs } from '../hooks/useDialogs';
import type { useExport } from '../hooks/useExport';
import type { useRevisionHistory } from '../hooks/useRevisionHistory';
import type { useTexFiles } from '../hooks/useTexFiles';
import type { PrecheckFindings } from '../lib/precheckPanel';
import type { AppearancePrefs } from '../lib/appearance';
import { baseName } from '../lib/paths';
import { relOf, type ProjectFile } from '../lib/projectFile';
import ExportProgress from './ExportProgress';
import ExportReportDialog from './ExportReportDialog';
import ExternalChangeDialog from './ExternalChangeDialog';
import HistoryDialog from './HistoryDialog';
import PaletteDialog from './PaletteDialog';
import PrecheckPanel from './PrecheckPanel';
import SettingsDialog from './SettingsDialog';
import ShortcutsDialog from './ShortcutsDialog';
import { AboutDialog, FieldDialog } from './SimpleDialogs';
import TemplateGallery from './TemplateGallery';
import TexFilesDialog from './TexFilesDialog';

type PaletteProps = ComponentProps<typeof PaletteDialog>;

// Every modal, panel, and prompt layered over the shell. Each group is the
// state App already holds for it, mostly a hook's return value.
export default function AppDialogs({
  dialogs,
  file,
  palette,
  settings,
  history,
  exporter,
  templates,
  conflicts,
  precheck,
  texFiles,
}: {
  dialogs: Dialogs;
  /** The active file: rename and go-to-line act on it. */
  file: {
    /** Null when no document is open. */
    path: ProjectFile | null;
    caretLine: () => number;
    rename: (name: string) => void;
    goToLine: (n: number) => void;
  };
  palette: Pick<PaletteProps, 'findFiles' | 'rank' | 'commands' | 'onOpenFile'>;
  settings: {
    prefs: AppearancePrefs;
    onPrefs: (p: AppearancePrefs) => void;
    precheckPopup: boolean;
    onPrecheckPopup: (on: boolean) => void;
  };
  history: ReturnType<typeof useRevisionHistory>;
  exporter: ReturnType<typeof useExport>;
  templates: Omit<ComponentProps<typeof TemplateGallery>, 'open' | 'onClose'>;
  /** Files changed on disk under unsaved edits. */
  conflicts: { files: ProjectFile[]; resolve: (choice: 'reload' | 'keep') => void };
  precheck: {
    findings: PrecheckFindings | null;
    open: boolean;
    popup: boolean;
    close: (dontShowAgain: boolean) => void;
    onJump: (file: ProjectFile, line: number) => void;
    onAddPackage: (target: ProjectFile) => void;
  };
  texFiles: ReturnType<typeof useTexFiles>;
}) {
  const { current, close } = dialogs;
  const name = file.path ? baseName(file.path) : '';
  return (
    <>
      <ShortcutsDialog open={current === 'shortcuts'} onClose={close} />
      <SettingsDialog
        open={current === 'settings'}
        onClose={close}
        prefs={settings.prefs}
        onChange={settings.onPrefs}
        precheckPopup={settings.precheckPopup}
        onPrecheckPopup={settings.onPrecheckPopup}
      />
      <FieldDialog
        open={current === 'rename'}
        title={`Rename ${name}`}
        label="New file name"
        initial={() => name}
        action="Rename"
        onClose={close}
        onSubmit={file.rename}
      />
      <FieldDialog
        open={current === 'goToLine'}
        title="Go to Line"
        label="Line number"
        initial={() => String(file.caretLine())}
        action="Go"
        onClose={close}
        onSubmit={(text) => {
          const line = parseInt(text, 10);
          if (Number.isFinite(line)) file.goToLine(line);
        }}
      />
      <AboutDialog open={current === 'about'} onClose={close} />
      <PaletteDialog
        open={dialogs.palettePrefix != null}
        initial={dialogs.palettePrefix ?? ''}
        onClose={() => dialogs.palette(null)}
        {...palette}
      />
      <HistoryDialog
        open={history.historyOpen}
        onClose={() => history.setHistoryOpen(false)}
        fileLabel={file.path && relOf(file.path)}
        availability={history.historyAvail}
        rows={history.historyRows}
        summary={history.historySummary}
        notice={history.historyNotice}
        restoringRev={history.restoringRev}
        onRestore={(rev) => void history.restoreRevision(rev)}
      />
      <ExportProgress run={exporter.run} onCancel={() => void exporter.cancelExport()} />
      <ExportReportDialog report={exporter.bundleReport} onClose={exporter.closeBundleReport} />
      <TemplateGallery
        open={dialogs.templateOpen}
        onClose={() => dialogs.template(false)}
        {...templates}
      />
      {texFiles.question ? (
        <TexFilesDialog
          install={texFiles.question}
          onDownload={texFiles.download}
          onLater={texFiles.later}
        />
      ) : null}
      {conflicts.files.length > 0 ? (
        <ExternalChangeDialog
          path={relOf(conflicts.files[0])}
          more={conflicts.files.length - 1}
          onReload={() => conflicts.resolve('reload')}
          onKeep={() => conflicts.resolve('keep')}
        />
      ) : null}
      {precheck.findings && precheck.open ? (
        <PrecheckPanel
          key={`${precheck.findings.target}:${precheck.findings.findings.length}`}
          precheck={precheck.findings}
          popupEnabled={precheck.popup}
          onJump={precheck.onJump}
          onAddPackage={precheck.onAddPackage}
          onClose={precheck.close}
        />
      ) : null}
    </>
  );
}
