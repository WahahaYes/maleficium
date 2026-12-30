import type { ComponentProps } from 'react';
import type { Dialogs } from '../hooks/useDialogs';
import type { useRevisionHistory } from '../hooks/useRevisionHistory';
import { useWorkspace } from '../hooks/useWorkspace';
import type { useTexFiles } from '../hooks/useTexFiles';
import type { AppearancePrefs } from '../lib/appearance';
import { baseName } from '../lib/paths';
import { createFile, renameFile } from '../lib/files';
import { relOf } from '../lib/projectFile';
import { decide } from '../lib/saveOpen';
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
  caret,
  palette,
  settings,
  history,
  templates,
  texFiles,
}: {
  dialogs: Dialogs;
  caret: { line: () => number; goToLine: (n: number) => void };
  palette: Pick<PaletteProps, 'findFiles' | 'rank' | 'commands' | 'onOpenFile'>;
  settings: {
    prefs: AppearancePrefs;
    onPrefs: (p: AppearancePrefs) => void;
  };
  history: ReturnType<typeof useRevisionHistory>;
  templates: Omit<ComponentProps<typeof TemplateGallery>, 'open' | 'onClose'>;
  texFiles: ReturnType<typeof useTexFiles>;
}) {
  const { current, close, naming } = dialogs;
  const buffers = useWorkspace((s) => s.buffers);
  /** The files changed on disk under unsaved edits. */
  const conflicts = [...buffers.keys()].filter((file) => buffers.get(file)?.conflict);
  return (
    <>
      <ShortcutsDialog open={current === 'shortcuts'} onClose={close} />
      <SettingsDialog
        open={current === 'settings'}
        onClose={close}
        prefs={settings.prefs}
        onChange={settings.onPrefs}
      />
      {naming?.does === 'rename' ? (
        <FieldDialog
          open={current === 'name'}
          title={`Rename ${baseName(naming.at)}`}
          label="New file name"
          initial={() => baseName(naming.at)}
          action="Rename"
          onClose={close}
          onSubmit={(name) => void renameFile(naming.at, name)}
        />
      ) : naming ? (
        <FieldDialog
          open={current === 'name'}
          title={`New file in ${relOf(naming.at) || 'project'}`}
          label="File name"
          placeholder="name.tex"
          initial={() => ''}
          action="Create"
          onClose={close}
          onSubmit={(name) => void createFile(naming.at, name)}
        />
      ) : null}
      <FieldDialog
        open={current === 'goToLine'}
        title="Go to Line"
        label="Line number"
        initial={() => String(caret.line())}
        action="Go"
        onClose={close}
        onSubmit={(text) => {
          const line = parseInt(text, 10);
          if (Number.isFinite(line)) caret.goToLine(line);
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
      {conflicts.length > 0 ? (
        <ExternalChangeDialog
          path={relOf(conflicts[0])}
          more={conflicts.length - 1}
          onReload={() => void decide(conflicts[0], 'reload')}
          onKeep={() => void decide(conflicts[0], 'keep')}
        />
      ) : null}
    </>
  );
}
