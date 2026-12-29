import type { ComponentProps } from 'react';
import type { Dialogs } from '../hooks/useDialogs';
import type { useRevisionHistory } from '../hooks/useRevisionHistory';
import type { useTexFiles } from '../hooks/useTexFiles';
import type { AppearancePrefs } from '../lib/appearance';
import { baseName } from '../lib/paths';
import { relOf, type ProjectFile } from '../lib/projectFile';
import ExternalChangeDialog from './ExternalChangeDialog';
import HistoryDialog from './HistoryDialog';
import PaletteDialog from './PaletteDialog';
import SettingsDialog from './SettingsDialog';
import ShortcutsDialog from './ShortcutsDialog';
import { AboutDialog, FieldDialog } from './SimpleDialogs';
import TemplateGallery from './TemplateGallery';
import TexFilesDialog from './TexFilesDialog';

type PaletteProps = ComponentProps<typeof PaletteDialog>;

// Every modal and prompt layered over the shell. Each group is the
// state App already holds for it, mostly a hook's return value.
export default function AppDialogs({
  dialogs,
  file,
  palette,
  settings,
  history,
  templates,
  conflicts,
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
  };
  history: ReturnType<typeof useRevisionHistory>;
  templates: Omit<ComponentProps<typeof TemplateGallery>, 'open' | 'onClose'>;
  /** Files changed on disk under unsaved edits. */
  conflicts: { files: ProjectFile[]; resolve: (choice: 'reload' | 'keep') => void };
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
        listed={history.listed}
        restoringRev={history.restoringRev}
        onRestore={(file, rev) => void history.restoreRevision(file, rev)}
      />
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
    </>
  );
}
