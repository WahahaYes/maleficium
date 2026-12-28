# Changelog

## Unreleased

Most of Maleficium was rewritten. A widget is now an ordinary web page in your project, you and your agents work in one session, and every compile reads its TeX files from your computer. Papers with widgets from 0.5.0 need changes, and some saved settings start over.

### Before you update

- **Widgets from 0.5.0 must be replaced.** `\interactive` is the only widget left, and it names a folder that holds an `index.html`. `\interactiveruntime`, the built-in and custom runtimes, live equations, document params and linked selections are gone, and a paper that uses one no longer compiles or exports. [examples/widgets/](examples/widgets/) has six folders to copy: a Vega-Lite chart, a Plotly chart, a 3D model, a sortable table, a video and a YouTube video. See [A folder widget](docs/INTERACTIVE-PAPERS.md#a-folder-widget).
- **Replace `maleficium-interactive.sty` in a paper that has it.** Delete the file and add the package again. With an older copy the PDF still compiles, but the export is refused with a message that says so. `framedomains=`, `resourcedomains=`, `\maleficiumtheme` and `\maleficiumreaderpdfnote` are gone: delete them. `\maleficiumcontents{on}` is now `{left}`.
- **Open only papers you trust.** Widgets run without asking, in the Article tab too, and may load anything from any site. A paper can also read and write files with your permissions while it compiles.
- **The first compile downloads the TeX files,** about 1.5 GB (3.1 GB on disk). The window asks first. After that no compile uses the network. **Help › Remove TeX Files…** deletes them.
- **Some things start over.** File History, deleted files and the choice of main file from 0.5.0 cannot be reached, nor can saved templates, though their files stay in the app's data folder. The theme, the layout and the recent projects are reset once.
- **Delete an old folder export once before you export over it.** The app replaces only a folder that this version or a later one wrote.
- **Agents start with `maleficium --mcp`, and their tools changed.** The separate `maleficium-mcp` is gone. There are 11 tools, every field is camelCase, and the old names have no aliases. See [MCP server](docs/MCP.md).
- **The macOS app needs macOS 14 or later.**
- **These folders are no longer read and can be deleted:** `.maleficium/` beside your papers, `maleficium-widgets/` in the app's data folder, and `maleficium-tectonic` and `poster-webview` in its cache folder.

### Changes

**You and your agents**

- **One session for all.** `maleficium --mcp` joins the app that is open, or starts it without a window. The preview and the status bar show an agent's compile like your own, and you can stop it. You and your agents have the same main file. See [The app and its agents](docs/MCP.md#the-app-and-its-agents).
- **Agents leave unsaved text alone.** An agent's delete or undo is refused, or skips the file, when you have unsaved text in it. Its searches find what you typed.
- **The app runs on without its window while an agent is connected.** Closing the window saves the open files. **File › Quit** ends everything. Starting Maleficium while it is open shows the open window.
- **The log says who did what.** The Log panel lists what you, an agent or the app did, and can be filtered. It no longer opens itself after a compile.

**The window**

- **The app follows changes on disk as they happen.**
- **The status bar says what the app did,** failed saves and exports included, and names a file by its path in the project.
- **A compile asked for while one runs waits its turn,** and reads the files as they are when it begins.
- **A bar offers a restart after Maleficium was updated.** Nothing compiled until then, and only the failed compile said why.
- **Filter files finds a file in any folder.**
- **With no project to reopen, the app opens the Welcome project.**
- **Save Project as Template and Import Folder as Template are gone.** The gallery lists the templates that ship with the app.

**Widgets and exported pages**

- **A widget is a web page like any other.** Links, downloads, forms, dialogs and fullscreen work in it, and `options={name=value}` lets several figures show one folder in different ways. It gets the reader's colours, fonts and colour mode.
- **A widget's poster is the PDF, PNG or JPEG that `poster=` names.** Without one, the PDF and the page show a box labelled "Interactive figure" until the widget runs. `alt=` is optional, with a warning.
- **An export replaces nothing unless it is told to.** The app asks, agents pass `overwrite: true`, and the command line takes `--overwrite`.
- **An export holds less.** A folder export has no `assets/`, `theme/` or `manifest.json`: posters are in `figures/`, and each widget is at its folder's own path. A single file no longer carries the PDF. The `hosted` profile is gone; use `folder`, which wrote the same.
- **`\maleficiumpdflink{top|end}` adds a link to the PDF.** There is none by default, and the line about the version of record is gone.
- **`\maleficiumcontents` places the contents list:** `left`, `margin`, `top`, `inline` or `off`.
- **TikZ drawings show in the exported page,** and so do figures from outside the project. `\graphicspath` and the page's description, language and canonical link work from any file of the paper.
- **A folder export opens from disk,** widgets included.
- **A site can put an exported paper between its own header and footer.** See [Hosting a bundle](docs/INTERACTIVE-PAPERS.md#hosting-a-bundle).
- **A reader stylesheet's variables take any CSS value.** The chart palette and the figure colours are gone from them.

**The command line**

- **`--data-dir`, `--cache-dir`, `--engine`, `--dumps` and `--tex` choose the folders and the engine.** So do `MFW_DATA_DIR`, `MFW_CACHE_DIR`, `MFW_ENGINE`, `MFW_DUMPS` and `MFW_TEX`.
- **`maleficium --version` and `--help` print and exit.** They opened the editor window.

### Fixes

- **Unsaved text is kept.** It could be lost when you closed a tab, quit, switched projects, reloaded the window, restored a revision, deleted a file, or renamed one onto a file that was open. Logging out, shutting down, and Quit in the macOS Dock still end the app without saving.
- **Nothing is replaced by surprise.** New File, a rename, Undo Delete, Replace All and an export could write over a file they should have left alone. What a save replaces is in File History before the file is written.
- **Undo stays in its file.** Ctrl+Z after a switch to another file put the first file's text into it.
- **Restore in File History writes only the file it lists.** Right after a switch it could write a revision of another file.
- **Undo Delete works after a restart.**
- **A stopped or failed compile keeps the last good PDF,** and an export of an older PDF says so. A failed export leaves the earlier file.
- **No engine is left running** when Maleficium is killed on Linux or macOS.
- **A damaged LaTeX format file no longer stops every compile.**
- **The preview and the Article tab follow the main file,** also after it is changed, renamed or deleted, and after a switch of project.
- **An error in a file included without `.tex`, or whose name has a space or brackets, points at that file.**
- **What is missing is said once:** a package, a font, a program such as `biber`, or a package that needs shell escape.
- **The keyboard stays where it belongs.** Dialogs and menus could send what you typed, or Enter, into the file behind them. Select All in the right-click menu selects the whole file.
- **Folders in the file tree open with one click and follow their files.**
- **The app takes less memory.** Every PDF you had opened stayed in memory until the app closed.
- **The exported page is closer to the paper.** It shows `\rule`, keeps side-by-side widgets clear of the text, shows no alt text as a caption, gives a short abstract the full width, leaves space after the date, and draws a template's math in dark mode. The arrow on a listing downloads it.
- **Text in non-Latin scripts is no longer cut inside a character,** which broke the Article tab and the export.
- **Windows:** jumping between the source and the PDF works on a network share, and when the main file's name has an accent. The installer removes the old `maleficium-mcp.exe`.
- **Linux:** the AppImage can open links and run `biber`.
- **An undefined environment with a long non-Latin name no longer breaks the Article tab and the export.** The warning about it cut the name inside a character.
- **Hover and Go to Definition work on the first entry of a `.bib` file saved with a byte-order mark.** They failed with an error.
- **A long theorem or reference in a non-Latin script keeps its 500 characters in `document_structure`.** It was cut at 500 bytes, about 170 characters of Chinese.
- **A `\rule` shows in the Article tab and the exported page.** It left a gap. It has the text's color.
- **Math in a template's text color shows in dark mode.** The equation of the article template was near-black on the dark page. Math in another color keeps it.
- **The arrow on a listing downloads the listing.** It did nothing.
- **The AppImage can start other programs.** Its own libraries broke those of the system, so links, Preview in Browser and `biber` could fail, and an agent could not start the app.
- **Two widgets side by side keep clear of the text after them.** With scripts off, in print and until the widgets ran, their captions lay over it.
- **"Deleted on disk" leaves the status bar once the file is back.** It stayed until something else was said there.
- **The Article tab loads after a compile.** Opened before the first PDF, or left on an error, it stayed so after a good compile until you pressed a button. While it is open, it now loads the article of each new PDF of the main file by itself, whoever compiled it. **Compile This File** on another file leaves it alone.
- **Compile works while a figure shows.** It asked for a `.tex` file to be opened first, though it compiles the main file whatever shows.
- **The warnings before a compile match the files it compiles.** They could miss a file just added or changed on disk, such as a package just added to the project, and text typed or deleted right before Compile.
- **The PDF and Article tabs stay in view.** In a pane of the default width, the Article tab's toolbar pushed both tabs out, and the button that hides the preview too while a compile ran. The toolbar now has its own row there.
- **An error in a file included without `.tex` has its row in the log.** With `\input{sec/a}`, an error or warning in `sec/a.tex` had no row to click and was missing from what agents get. The same goes for the project's own `.sty` and `.cls` files.
- **`\input{sec/a.1}` finds `sec/a.1.tex`, and `\include{sec/b.tex}` finds `sec/b.tex`.** Go to Definition on such a name found nothing, and the file was missing from the checks before a compile and from the files, references and citations agents get.
- **The Windows installer removes the old agent server and long cached paths.** Installing over 0.5.0 closes and removes `maleficium-mcp.exe`, which an agent set up with it would keep running. An uninstall with "Delete the application data" also removes cached files with very long paths.
- **An export of a PDF older than the last compile says so.** After a failed or cancelled compile, an export still uses the last good PDF, and it reported plain success. A warning now says that the PDF, or the one behind a web page, is older than the last compile: in the status bar for a PDF, in the export report for a web page, and for agents in `warning` or `warnings`. A session knows only of the compiles it ran itself since it started: the app's, which agents share, or an agent's private one.
- **A search right after a save finds the saved text.** For about a quarter of a second after a save, rename, delete, undo of a delete, restore or added package, search, Go to Definition and what agents read of the document still had the files from before.
- **PDFs do not pile up in memory.** Each PDF you opened, and each recompile, kept its memory until the app closed. Now only the PDF that shows does.
- **The preview follows the main file.** It kept the PDF this window last compiled after you made another file the main one, and after the main file was renamed or deleted. Export PDF, Preview in Browser and the paper bundle go by the same file.
- **The preview empties when its PDF is cleaned.** It kept showing the deleted PDF, which could no longer be exported.
- **Closing a file saves it, showing or not.** A file open in another tab lost its unsaved text when it was closed, by its tab, Close Others, Close All or a switch of project. A replace in open files leaves such text.
- **Restoring a revision keeps unsaved text.** It dropped what was typed since the last save. The file is now saved first, so that text is in its File History, and nothing is restored when it cannot be saved.
- **Undo Delete brings back unsaved text.** Deleting an open file dropped what was typed since its last save. The file is now saved first, and one that cannot be saved is not deleted.
- **Undo Delete works after a restart.** It forgot what was deleted when the app closed or another project was opened. It now restores the files of the project that were deleted in Maleficium, by you or by an agent, the last one first, and the menu names the file. One whose place another file has taken is passed over, and those deleted with 0.5.0 or earlier are not found.
- **Quitting saves unsaved text.** Closing the window or Quit lost what was typed right before, and what a replace changed in files open in other tabs. Every open file is now saved first. Quitting also waits for a replace, rename, delete or restore that is still running. When a file cannot be saved, the app names it and asks whether to close without saving. It also asks when a save takes too long, or when the window does not answer. Text typed while a save was running was marked as saved and could be lost: now it is saved next. Logging out or shutting down, and on macOS Quit in the Dock, still end the app without saving.
- **A deleted main file is no longer the main file.** Compile and the next launch failed on it. The app and agents now find another main file, or say that there is none, and the deleted one is the main file again once it is back. A main file you chose stays it when you or an agent rename it or its folder.
- **A stopped compile keeps the last good PDF.** One that was cancelled, ran out of time or was killed while the engine wrote the PDF left it cut off: the preview showed a load error, also after a restart, and an export was cut off. The PDF, and what the preview needs to jump between it and the source, are now replaced only when a compile succeeds. When another program keeps the PDF from being replaced, the compile fails and says so.
- **Clean Build Output waits for no compile.** Used while a compile ran, it could leave the preview empty with a PDF there. It is now refused until the compile or export that uses the outputs has ended.
- **The window finds the session again.** When the app could not connect the window to its live updates at the start, the preview stayed empty after a compile and a change of the main file did not show. It now tries again until it works.
- **No engine is left running when Maleficium is killed.** On Linux and macOS a compile went on, with no time limit, after the app or an agent's server was killed, and after Ctrl-C during `export`. The engine now ends with the program that started it.
- **A failed add of the interactive package leaves no file.** On a full disk it left part of the file, and the next try said that the file already exists.
- **A failed PDF or zip export leaves the earlier file.** An export over an earlier one emptied it first, so a full disk lost both.
- **Coming back from an image leaves the caret where it was.** The editor went to the last jump again, or selected the last search hit again, so the next key replaced that text.
- **A compile that misses something says so once.** A missing package, font or program, or a package that needs shell escape, is named in one text for the status bar, the log, agents and `export`. Without `biber`, the window said it twice in different words. Any other failure shows the engine's own error, also when many warnings came before it.
- **The status bar says "success" only of a compile.** It put the last compile's result and green dot before any message, such as a failed save.
- **A save waits for the one before it.** Saving, compiling, switching files or closing while an autosave of the same file was running could report that the file had changed on disk, when the app itself had just written it.
- **A save does not wait for an article.** On a computer with few processor cores, an article that was being built held up saves, search and whatever else the window asked for until it was done.
- **Undo stays in its file.** Ctrl+Z after a switch to another file put the first file's text into it, and autosave wrote it. Each open file has its own undo history, which is there when you switch back.
- **Reloading the window no longer drops unsaved text.** Refresh or Reload in the right-click menu does nothing. On Windows, F5 and the browser's other shortcuts do nothing either, and Ctrl+R with the cursor in the Article tab no longer reloads the window.
- **Enter in a dialog does what its button does.** Enter in Go to Line put an empty line in the file. In the file tree, Enter in Rename and in the two New File dialogs opened another file and left the dialog up, and in New Project from Template it did nothing. Enter on a file, a folder or the + button in the tree could open another file as well. A key held down stays with the dialog or menu it was pressed in: Enter held in Go to Line added empty lines to the file, and in New File it opened the dialog again.
- **Select All in the right-click menu selects the whole file.** It could select only part of a long file, so the next key replaced that part and left the rest.
- **A command picked in a menu keeps the focus it gives.** After Select All, Expand Selection, Shrink Selection or Find… in a menu, typing did nothing, because the menu took the keyboard back to its title.
- **An open dialog keeps the keyboard when a file opens behind it.** What was typed went into that file, and Escape did not close the dialog.
- **Go to Line opens with the caret's line, selected.** It showed the line of the last jump, and typing added to it. The rename dialogs select the name too.
- **A folder in the file tree opens with one click and follows its files.** The project's top folders looked open but showed nothing until a second click, a folder three levels down never showed its files, and an open folder did not show files that came, went or were renamed in it.
- **Search results follow a replace and its undo.** They still showed the old text of files open in the editor.
- **The editor's line numbers follow the theme.** Their column was white in a dark theme.
- **An agent leaves a file with unsaved text alone.** Undoing a replace put the old text on disk under what you were typing: it now skips that file, and says so. Deleting took the file away under it, and undoing a delete or adding the interactive package made one there: these are now refused. It holds too for an agent that opened a folder around your project or inside it, whose searches now also find what you typed.
- **Undo and rename never replace a file.** Undo Delete and a rename are refused when a file is already at the destination. An open file does not take the name of another open one either: when that one had been deleted outside the app, its unsaved text was lost. Undoing a replace, or restoring a revision, leaves a file alone when history cannot keep what it holds now, and the window says why, for each file an undo left. A replace that would grow a file past the 2 MB history keeps is refused before anything is written.
- **Deleting or renaming a link acts on the link.** A delete trashed the file the link led to, and could not be undone. A broken link can be renamed and deleted.
- **A link that leaves the project is not followed.** Its folder is not listed, search does not find text in it, and changes in it are not reported.
- **A project path has one spelling.** Operations take a path relative to the project, with no `..`; an absolute path is refused, `export --main` included. On Windows a name that holds a `:`, or ends in a dot or a space, is refused, a new project's folder name included.
- **A project on a Windows network share syncs from the editor to the PDF.** Double-click in the editor found no page in a project opened by `\\server\share` or a mapped drive. Such a project's paths now read `\\server\share\…`, without `\\?\UNC\`.
- **Sync works on Windows when the main file's name has an accent.** Neither direction found a place.
- **A save is refused when the file on disk cannot be read.** It was written without checking for outside changes.
- **What a save replaces is in history before the write.** A save that failed on a full disk left a cut-off file and no copy of its old text. The file now gets its old text back, and the error says so, or that the text is in history, or that it is gone.
- **A new file never replaces one.** A second New File… emptied the first `untitled.tex`, and Ctrl+S on a figure's preview could empty the figure. The first is refused with "already exists", and the second does nothing.
- **Replace All checks every file on disk first.** It overwrote an edit another program had just made. A file that changed since the preview, or takes no writes, is named, and nothing is replaced. Each file is checked once more right before its write. When one has changed or its write fails, the files already written get their old text back, but for any edited since, which the error names.
- **The replace preview shows the text around each match, not the whole line.** A very long line with many matches ran out of memory.
- **An export does not write through a link.** A pdf or zip sent to a link replaced the file it led to.
- **`\maleficiumcontents{margin}` hangs the list in the margin in every font.** With a narrow text font the page was too small for it, and the list stayed in the text. It still does with `\maleficiummeasure{full}`, which leaves no margin.
- **A short abstract is as wide as the text.** Beside a contents list it shrank to its words and sat in the middle.
- **A widget with no caption shows no caption.** In the exported page, a widget outside a captioned figure showed its `alt=` text as a visible caption under it. Alt text is now only the poster's alt, for screen readers, and a numbered or labelled widget shows its number or label alone.
- **A paper's date no longer runs into its first paragraph.** In the exported page, a paper with no abstract now leaves the same space after its date as one with an abstract.
- **A paper that drops its widgets and the package has none.** The widget list and the exports refused such a paper, asking for a recompile that did not help. A compile that fails keeps the widgets of the last good one.
- **An exported page shows figures from the whole project.** A path with `..`, such as `\includegraphics{../figures/plot}` in a paper with a folder of its own, showed a placeholder; now only a path that leaves the project does.
- **A compile still running at a project switch leaves the new project alone.** Its PDF, message and warnings showed in the project opened meanwhile, which was not compiled. The new project now compiles once that run ends, and until then shows no PDF or article of another project. **Compile this file** in its file tree waits for that run too, where it did nothing.
- **A project inside another one saves its files as its own.** With a folder opened first and then a folder in it, the inner project's saves were kept in the outer one's history, and its own File History missed them.
- **The project you open last is the one that opens.** When two were opened in quick succession, the slower one could replace the other, or show its files in the other's tree. A figure that was showing also stayed on show in the next project, and a compile asked for just before the switch opened the old project again.
- **A click in the PDF saves the file you leave.** When it led to another file, the one you were editing kept its unsaved text until you came back to it.
- **Export Project as Zip includes unsaved text.** It left out what was not saved yet. Every open file is now saved first, and when one cannot be saved the export stops and names it.
- **Choosing a main file says when it could not be recorded.** The choice had no effect, and nothing said so.
- **A save refused because the file changed on disk asks what to keep.** It could fail with only a line in the log.
- **A cancelled compile is reported as cancelled.** A cancelled or superseded run's outcome names `cancelled` as its failure.
- **The app does not start without a usable data folder, and names it.** It crashed, on Windows without a word and on Linux without naming the folder; on macOS it opened and could not keep its state.
- **`maleficium --version` and `--help` print and exit.** They opened the editor window. `--version` prints the version, `--help` lists every mode, and any other unknown argument prints the usage to stderr and exits with code 2, without opening a window.
- **Filter files finds a file in any folder.** It looked only at the names in the project folder itself, and at no more than the rows shown. The tree is cut down to the files whose name matches and the folders that hold them; the name of a folder does not count. Clearing the filter brings back the folders as they were open, and opening another project clears it. Folders also stay open while the project search is up. As in Go to File, linked files are not found.
- **A damaged LaTeX format file no longer stops every compile.** A power loss could leave the file, which the first compile makes in the app's cache folder, empty or cut off, and every compile then failed until you deleted it. The compile now makes it again and goes on.
- **Restore in File History writes only the file it lists.** Right after a switch to another file or project, the list could still be the earlier file's, and Restore wrote a revision of the file now showing.

## 0.5.0 - 2026-12-04

### Changes

- **Exported papers can describe themselves to search and sharing.** `\maleficiumdescription{...}`, `\maleficiumlanguage{...}` and `\maleficiumcanonical{...}` in the source set the reader page's description, language and canonical link; the description is otherwise the abstract and the language `en`. The PDF ignores them, and a value the export cannot use is dropped with a warning.
- **The app adds `maleficium-interactive.sty` for you.** When a compile or the pre-compile warnings say a project lacks the package, the message offers **Add it to the project**: the app writes its own copy next to the main file, never over one already there, and compiles again. Agents get the same action as `scaffold` with `add_interactive_package`.
- **Widgets waiting for approval no longer interrupt you.** A compile that finds HTML widgets or custom runtimes you have not approved shows their count in the status bar instead of asking about each one in turn; click it, or the Article tab's banner, to review them in View › Widgets.
- **Custom runtimes are approved and revoked like widgets.** View › Widgets offers Approve and Revoke for both kinds, where runtimes had Allow and Deny, and Revoke appears only on something approved. The saved decision, the `runtime.decided` event and a paper bundle's `fallback` say `approved` and `revoked` (the bundle's `denied` becomes `revoked`). A project whose approvals 0.4 saved with a runtime decision opens with none: approve its widgets and runtimes again in View › Widgets.
- **The untitled document is a tab like any file.** It shows as `hello.tex` in the tab row from launch, carries the unsaved dot once you type in it, and Close File resets it. Opening a file or a project replaces it, and closing the last file brings back a fresh one.
- **Shortcut labels follow the platform.** On macOS, menus, the command palette and the shortcuts list show `⌘`, `⇧` and `⌥` where they showed Ctrl, Shift and Alt.
- **Keyboard shortcuts follow their menu commands.** A shortcut does nothing while its command is disabled, so Ctrl+R does not start a second compile during one and the zoom keys do nothing with no PDF open. The shortcuts list names each command by its menu path, such as View › Zoom › Zoom In.
- **Menus list their commands in groups.** A divider separates the groups in every menu: in File, opening, creating, the open file, exporting and build output each sit together, so Save, Close File and Set as Main File are neighbours; in Tools, Cancel Compile sits with Compile; in View, Zoom sits before Theme.
- **First launch says what to do next.** With no project open, the side column offers Open Project, New Project from Template and Open the Welcome Project, then your recent projects (hover for the full path), and the preview reads `No PDF yet. Compile with Ctrl+R.`
- **Hide and show are icon buttons.** The preview's hide control sits at the right end of its PDF/Article tab row, and a collapsed preview leaves a narrow strip with a show button. The log's clear, collapse and expand buttons are icons with tooltips.
- **The side column resizes.** Drag its right edge, or focus the edge and press the arrow keys, to set its width between 200 and 520 px; the width is remembered between launches. The outline's filter field fills its row and reads `Filter`.
- **Interface scale and editor size are one slider each.** The slider carries S, M and L marks at the sizes the buttons set, and the heading shows the live value.
- **The status bar uses icons with tooltips.** The compile dot, pre-compile warnings, restorable deleted files and revision count are icons beside their counts; hovering one (or the compile message, which stays truncated) shows its full explanation.
- **Compile status shows in the status bar only.** The menu bar keeps the compile button, and the editor has no caption under it.
- **Live equations.** A `liveequation` is an equation whose numbers a reader can change: the PDF shows the values at their defaults, and the exported paper adds controls that recompute them in the text or, with `mode=widget`, in a frame of its own. See [Live equations](docs/INTERACTIVE-PAPERS.md#live-equations).
- **Document params.** `\maleficiumparam{name}{default}[min,max,step]` outside an equation declares a number the whole paper shares, `\paramcontrol{name}` places its slider, and `bind={local=name}` hands it to a widget. The PDF shows the default; in the exported paper the text, live equations and bound widgets follow the control. `chart@1` sets the spec's param of the bound name. See [Document params](docs/INTERACTIVE-PAPERS.md#document-params).
- **Widgets share their own params.** A custom runtime may declare `params` in its `runtime.json` (contract 3) and draw their controls with the widget kit. `bind={local=name}` on a param the runtime owns exports it under a document name, so one widget's slider drives every widget bound to that name. Bound to a param the paper declares, the widget takes it over, and the text and live equations follow it.
- **Linked selections.** Brush a range or pick points in one widget and the others follow: a runtime declares `selections` in its `runtime.json` (contract 3), each a set of keys or one interval, and every widget bound to the same name with `bind={local=name}` may set it and hears the others. `chart@1` has `select` (keys) and `brush` (an interval), mapped to the spec's Vega-Lite selection or plain param of that name, and the kit's `controls.brush` draws a brush on any plot. The PDF prints every figure unselected. See [Linked selections](docs/INTERACTIVE-PAPERS.md#linked-selections).
- **Your own HTML can read document params.** `\interactive[bind={local=name}]` gives an author page that speaks the bridge the param read-only, in its `init` and as it changes. The author docs now say what an `\interactive` page must be to export: self-contained, with nothing fetched at run time and no `eval`.
- **Every built-in runtime runs on the widget kit.** `chart@1`, `table@1`, `model@1`, `plotly@1` and `video@1` are now thin shells over the kit's modules (`chart`, `table`, `scene3d` for three.js, `plotly`, `layout`), which custom runtimes can list too. A bundle stores Vega, three.js and Plotly once each, however many figures use them, instead of once per figure.
- **A custom runtime can extend a built-in.** `"extends": "chart@1"` (or `model@1`, `plotly@1`) in `runtime.json` starts from the built-in's package and replaces only the files and fields the runtime gives, such as chart@1's tooltip. See [Extending a built-in](docs/RUNTIMES.md#extending-a-built-in). The `runtime_read` scaffold's `from: model@1` fork is gone: scaffold with `extends: model@1` instead, which no longer vendors three.js. See [Document params](docs/RUNTIMES.md#document-params-protocol-2).
- **An agent can see the runtime it builds.** `runtime_read` gains `render`: it draws a library draft (or a project's installed copy) on the package's own samples, with the options, size and colour set you give, and returns the PNG as an image. It runs headless and offline, without approval, and never inside the editor. A plain `scaffold` takes `kit: "scales,axes,controls"` to start a draft on those kit modules, and `describe` carries the whole reference: with `cluster: runtime_read` the runtime contract and the kit's API, with `cluster: widget` the widget macros and document params. See [Authoring flow](docs/RUNTIMES.md#authoring-flow-scaffold-validate-render-install-approve-export).
- **The MCP tools are grouped by what they act on.** The 43 tools became 17, each taking an `action`: `paper` compiles, `export_write` writes PDFs, zips and bundles, `structure` reads the document's outline and references, and so on. Old names are gone, with no aliases, so a client that calls them must move to the new ones. Each old tool's new tool and action:

  | Old tool             | New tool          | Action                                |
  | -------------------- | ----------------- | ------------------------------------- |
  | `grant`              | `session`         | `grant`                               |
  | `info`               | `session`         | `info`                                |
  | `list`               | `file`            | `list`                                |
  | `read`               | `file`            | `read`                                |
  | `compile_run`        | `paper`           | `start`                               |
  | `compile_poll`       | `paper`           | `poll`                                |
  | `compile_cancel`     | `paper`           | `cancel`                              |
  | `diagnostics`        | `paper`           | `diagnostics`                         |
  | `precompile_checks`  | `paper`           | `prechecks`                           |
  | `offline_readiness`  | `paper`           | `readiness`                           |
  | `output_stamp`       | `paper`           | `output` (also `export_read` `stamp`) |
  | `log_tail`           | `paper`           | `log`                                 |
  | `export_pdf`         | `export_write`    | `pdf`                                 |
  | `export_zip`         | `export_write`    | `zip`                                 |
  | `export_bundle`      | `export_write`    | `bundle`                              |
  | `preview_bundle`     | `export_write`    | `preview`                             |
  | `templates`          | `scaffold`        | `list`                                |
  | `new_from_template`  | `scaffold`        | `create`                              |
  | `synctex_forward`    | `sync_view`       | `forward`                             |
  | `synctex_inverse`    | `sync_view`       | `inverse`                             |
  | `snippet`            | `sync_view`       | `snippet`                             |
  | `snippet_render`     | `sync_render`     | `render`                              |
  | `delete`             | `file_mutate`     | `delete`                              |
  | `undo`               | `file_mutate`     | `undo`                                |
  | `outline`            | `structure`       | `outline`                             |
  | `file_graph`         | `structure`       | `file_graph`                          |
  | `labels_refs`        | `structure`       | `labels_refs`                         |
  | `citations`          | `structure`       | `citations`                           |
  | `document_structure` | `structure`       | `document_structure`                  |
  | `definition`         | `structure`       | `definition`                          |
  | `search`             | `search`          | `search`                              |
  | `find_files`         | `search`          | `find_files`                          |
  | `replace_preview`    | `replace`         | `preview`                             |
  | `replace_apply`      | `replace`         | `apply`                               |
  | `replace_undo`       | `replace`         | `undo`                                |
  | `widgets`            | `widget`          | `list`                                |
  | `widgets_status`     | `widget`          | `status`                              |
  | `widget_check`       | `widget`          | `check`                               |
  | `runtime_scaffold`   | `runtime_read`    | `scaffold`                            |
  | `runtime_validate`   | `runtime_read`    | `validate`                            |
  | `runtime_install`    | `runtime_install` | _(unchanged)_                         |
  | `app_windows`        | `presence`        | `windows`                             |
  | `app_request_open`   | `presence`        | `request_open`                        |

  Two tools are new. `export_read` reads export state without writing anything (`stamp`, `status`, `cancel`), and `describe` returns one tool's schema, hints and examples. `sync_render` is for the app only; a model reads a page region as an image with `sync_view` `snippet` and `with_image`.

- **Export from the command line.** `maleficium export <project> --main main.tex --out <dest>` compiles a paper and writes its bundle without opening a window, for CI and site builds. `--single-file` writes one file, and `--deny-warnings` fails on any export warning. Nothing is approved from the command line, so unapproved widgets export as posters. See [docs/MCP.md](docs/MCP.md#one-shot-export-command).
- **Reproducible exports.** With `SOURCE_DATE_EPOCH` set, the same sources export to a byte-identical bundle, PDF included. Without it, each compile stamps the PDF with the time it ran.
- **Bundles record their source.** The manifest's `source.digest` covers the project's source files and the export's profile and main file, so a site that keeps an old export can tell whether it still matches its source.
- **Anchors a host can rely on.** A bundle keeps one `<title>`, one plain `<main>` and its policy first in `<head>`, in every future format, so a site can add its own head tags and links to exports it keeps for years. See [Hosting a bundle](docs/INTERACTIVE-PAPERS.md#hosting-a-bundle).
- **Drop the version-of-record line.** `\maleficiumreaderpdfnote{off}` removes "paper.pdf is the version of record." from the exported page. The PDF still ships.
- **A runtime may take no sources.** A runtime that only follows params, such as a readout of a value another widget owns, declares `"sources": {}` (contract 3) and needs no samples. Its widget takes an empty main argument: `\interactiveruntime[runtime=lag-readout@1, alt={...}, bind={window=window}]{}`. See [A runtime with no sources](docs/RUNTIMES.md#a-runtime-with-no-sources).
- **The main argument is the primary source.** Naming the runtime's primary role in `sources=` with the main argument's file again is now the same source, where the export used to refuse it. Another file there is still an error, and the compile's diagnostics and `widget` `check` now report it in the export's words, as they do everything the export would refuse about a widget's sources and options: an undeclared role or option, a wrong extension, a missing primary file, a file outside the project or over its role's size cap. `widget` `check` on a custom widget reports its runtime's approval.
- **The Log panel shows what you did and what TeX said.** Timing probes (page renders, PDF load, frame times, tree and index timings) stay in the event log file and out of the panel.
- **Each compile starts under its own line in the Log panel.** A divider names the file and the time, so an earlier run's errors read as that run's.

- **A remote video's url and checksum are checked early.** A non-https `remote=` and a `sha256=` its local copy does not match now show in the compile's diagnostics and `widget` `check`, in the export's words, instead of only at export.

### Fixes

- **Shortcuts stay out of open dialogs.** With a dialog up, such as a widget approval prompt, `?`, Ctrl+P and the other shortcuts no longer open a second dialog over it; Escape and Enter still go to the dialog.
- **Deleting the open file shows another one.** The editor kept showing the deleted file's text under its old name; now the most recently opened remaining file shows, or a fresh untitled document. Renaming a previewed file keeps the preview on it.
- **Saving the untitled document tells the truth.** Cancelling its save dialog no longer reports "saved", a completed save clears its unsaved mark, and a write that fails says "save failed" instead of passing silently.
- **A compile that misses a package says so once.** When a project uses a `.sty` or `.cls` the TeX bundle lacks, the status bar and the Log panel each name it once.
- **Shift+Alt+Right and Shift+Alt+Left expand and shrink the selection.** In the editor, the shortcuts the Selection menu shows for Expand Selection and Shrink Selection ran CodeMirror's syntax selection instead of those commands.
- **The runtime scan no longer flags script bodies or XML namespaces.** An inline `<script>` or `<style>` line such as `var src = x;` was read as a file reference, and `createElementNS('http://www.w3.org/2000/svg', ...)` as a remote load, so valid runtimes failed validation. The attribute checks now read only the markup, and the XML namespace names are exempt.
- **Ctrl+A in a text field selects that field's text.** In the file filter, the search field and dialog fields it no longer selects the editor's document; outside any text field it still runs Select All.
- **Posters and renders say what a headless host needs.** On Linux with no display, `runtime_read` `render` and compile-time posters say they need a desktop session (or `xvfb-run`), that validate, install and live export still work, and to ask the user to render or approve the runtime instead. A render that times out names the bridge step it waited for.
- **Screen readers announce plain submenu entries as menu items.** Entries such as File > Open Recent and Export Paper Bundle were announced as radio buttons; only entries with a checked state are now, and top-level toggles are announced as checkboxes.

### For contributors

- **One formula language, three evaluators.** The reader's interpreter (`embed-runtime/src/expr.ts`, which holds the grammar), the package's `l3fp` path and the app's check are held to the shared cases in `embed-runtime/src/expr.vectors.json`, which a new `liveeq` e2e suite also runs. The bundle manifest gains an optional `equations` list (schema `paper-bundle-2`).
- **The macOS smoke test hides Xcode and the Command Line Tools for real.** It used to only point `DEVELOPER_DIR` at an empty folder, so the runner's tools stayed usable. It now moves every `/Applications/Xcode*.app`, `/Library/Developer/CommandLineTools` and `/usr/local`'s `lib`, `opt` and `Cellar` aside (on Apple silicon too) before the compile and launch probes, and fails unless `xcode-select -p` fails, as on a Mac that never had them.
- **The Windows smoke test hides the Visual C++ runtime.** Narrowing `PATH` to `System32` left the runner's runtime in place, since it lives in `System32`, so only the clean VM caught a binary that loads it at run time. The smoke now renames every `vcruntime140*`, `msvcp140*` and related DLL in `System32` and `SysWOW64` aside for the compile and launch probes, then restores the files with their ACL and owner. The DLL allowlist now also reads each binary's delay-load imports, which a launch alone can miss.
- **House rules are checked by necro.** `necro.yaml` and `necro/` hold the repository's rules, the pre-commit hooks run them, and `necro.baseline.yaml` records the existing hits so new code cannot add more.
- **Cleaning goes by tier.** `npm run clean` removes intermediates (`dist/`, `out/`, `coverage/`), `npm run clean-cache` also removes the caches (cargo incremental sessions, the harness target, harness worktrees), and `--all` removes the target dirs and `node_modules`. `--dry-run` shows what would go. It refuses to remove caches while a build or the app may be using them. `docs/BUILDING.md` lists each generated file's tier.
- **Rust 2024.** The crates use the 2024 edition and style, and `rust-toolchain.toml` pins Rust 1.100.0 everywhere: development, CI on every OS and Docker.
- **A Makefile.** `make check` runs the pre-commit hooks on every file and then the full check gate; `make help` lists the targets.
- **The engine is rebuilt when a library it links changes, not when CI's runner image does.** `scripts/engine-key.sh` now names the system libraries the engine links statically, by the package version that provides each (`--libs` prints the list), beside its sources. CI's engine cache used to be keyed on the runner image instead, so every image rollout rebuilt the engine on each OS, and a local `build-engine.sh` kept an engine built against a library that had since been updated. A current engine also skips the static library builds now.
- **An Ubuntu mirror outage no longer fails CI.** The package smoke's clean Ubuntu containers fetched from `archive.ubuntu.com` and `security.ubuntu.com`, so an outage of those hosts on 2026-12-01 failed every build. They now use the runner's own mirror (`APT_MIRROR` in `e2e/package-smoke.py`), and apt retries failed downloads in the containers and on the runner.
- **The AppImage packs with pinned tools.** Tauri fetched linuxdeploy's AppImage plugin from its moving `continuous` release, and a rebuild there on 2026-12-01 broke the AppImage repack overnight. `scripts/appimage-plugin.sh` now puts a pinned, checksum-verified release in Tauri's tool cache before `package.sh` builds, and `repack-appimage.sh` uses the same copy.
- **CI's Rust caches survive runner image updates.** rust-cache keys on every installed toolchain, and a runner image that ships its own stable Rust beside the pinned ones changed every key, so jobs on a newer image rebuilt both workspaces from scratch and saved a second copy. The setup action now removes every toolchain but the pins first.

## 0.4.2 - 2026-10-25

### Changes

- **Plotly figures.** `\interactiveruntime[runtime=plotly@1, alt={...}]{charts/fig.json}` shows a figure saved with Python's `fig.write_json()`, with Plotly's hover. It takes the paper's style in light and dark mode: backdrop, ink, font, palette, colour scales, hover labels and tables. Colours Plotly Express copied from its default template follow the paper too. Anything you set yourself wins, and `template=figure` keeps the figure's own template. Leave out `poster=` and Maleficium renders the poster.
- **Reader styles reach the widgets.** The `--m-*` theme tokens a `\maleficiumreaderstyle` stylesheet sets on `.m-reader` and `.m-reader[data-theme=dark]` now reach every widget and rendered poster, not only the page. Set `--m-cat-1` to `--m-cat-8` to recolour every chart that uses the paper's palette. A value the theme does not allow is left out with an export warning.
- **One macro for every runtime widget.** `\interactivemodel`, `\interactivechart`, `\interactivetable` and `\interactivevideo` are gone. Write `\interactiveruntime[runtime=model@1, ...]{models/mesh.glb}` (or `chart@1`, `table@1`, `video@1`) with the same options as before. A paper that still uses the old macros stops compiling until it is changed. `\interactive` for your own HTML is unchanged.
- **Table and video options work from LaTeX.** A table (`runtime=table@1`) takes `sort=`, `filter=`, `columns=`, `format=` and `maxrows=`, and a video (`runtime=video@1`) takes `loop=` and `muted=`. The runtimes read them, but the package refused them, so no paper could set them. Separate the items of a list with `;`. A key the widget's runtime does not declare fails the compile and names the widget type.
- **Exported papers load widgets as you reach them.** Each interactive figure shows its poster until you scroll near it, and only then starts its widget, so a paper opens faster and a widget you never scroll to never runs. A folder bundle does not even download it. A widget also waits while its tab is in the background, and one held back for approval never starts. Once started, a widget stays live.
- **Video posters from a moment of the video.** A video takes `at=`, a time in seconds: with it, `poster=` is optional, and Maleficium renders the frame at that time as the poster when you compile. The live video starts at the same frame. The frame is rendered in a separate process that is stopped when it overruns its time limit, so a video that never finishes seeking cannot hang the editor. A frame that comes back blank is refused rather than used, and the widget keeps its placeholder. Tested on Linux; on macOS and Windows it is untested.

### Fixes

- **The Linux `.deb` installs on Ubuntu 26.04.** It depended on `libicu74`, `libpng16-16t64` and `libxml2`, which do not exist under those names on Ubuntu 26.04 (or on Debian 12), so `apt` refused it there. The engine now carries ICU, libxml2, libxslt, graphite2, FreeType, fontconfig and libpng inside itself, and the package depends only on GTK 3, WebKitGTK 4.1 and `libstdc++6`. Checked in CI with a dry-run install on Ubuntu 24.04 and 26.04. The oldest base is unchanged (glibc 2.39, Ubuntu 24.04), and the engine grows from about 80 to 118 MB.
- **The macOS app needs nothing installed first.** The bundled engine linked ICU, FreeType, libpng and graphite2 from Homebrew, so on a Mac without Homebrew every compile failed with `Library not loaded: libicuuc.78.dylib`. The engine now carries those libraries inside itself and links only what macOS ships. Checked in CI with Homebrew and the developer tools hidden; not yet on a Mac that never had them.

### For contributors

- **Paper bundles are format 2.** Built-in widgets bind through their `runtime.json` the way custom runtimes do: options arrive typed and defaulted, PDF-only ones like `pdfrows` stay out, and the manifest's `runtimes` lists every runtime a live widget runs, each flagged `builtin` or not. The new `paper-bundle-2` schema leaves the widget type open, and the reader mounts whatever `runtimes` lists instead of keeping its own list of kinds. The Article tab logs where each figure settled (`article.widget`).

- **Built-in runtimes have manifests.** Model, video, table and chart each declare a `runtime.json` beside their source, read from one registry in the app; a test fails when any list of widget kinds drifts from it. A custom runtime's `runtime.json` that uses `kit`, `params` or `extends` is refused as reserved for a later contract.
- **Widget behaviour follows the manifests.** Which source a widget needs, which role may be `remote=`, how its poster is made (rendered, cropped from the PDF, or given by the document) and which poster options it takes now come from its runtime's `runtime.json`, not from code per kind. The generated TypeScript `WidgetType` is a plain string for now. Poster errors name the runtime and why: `table@1 posters are cropped from the PDF, nothing to render`.
- **The package smoke test checks that a release needs nothing installed first.** CI runners have Homebrew, vcpkg, MSYS and the Visual C++ runtime, so a package that quietly depended on any of them passed. `e2e/package-smoke.py` now lists every binary's libraries on each OS and fails on any outside the system's own or the package's (macOS `otool -L` over the whole `.app`, Windows PE imports over every `.exe` and `.dll`, Linux ELF `DT_NEEDED` against the C library and the `.deb`'s Depends, or against the AppImage's contents plus the host libraries AppImages assume), with one report format. macOS runs its compile and launch probes with Homebrew and the developer tools moved aside; Windows runs them with only `System32` on `PATH`. The Windows Visual C++ denylist is now an allowlist of the 17 system DLLs the binaries import.
- **CI shares its npm and engine steps.** `.github/actions/npm` and `.github/actions/engine` replace the copies in the build, e2e and fixture jobs, and the macOS Homebrew packages are listed in `scripts/macos-brew.txt` beside `linux-deps.txt` and `vcpkg-ports.txt`. The macOS engine builds graphite2 1.3.14 statically from a checksum-pinned release, because Homebrew ships only a dynamic one.
- **Pre-commit.** Whitespace hooks (trailing whitespace, end of file, line endings, UTF-8 BOM) run, pre-commit and the release scripts run through `uv`, and the large-file check skips binary media and HTML. `.gitattributes` marks vendored and generated files so they stay out of the language statistics.

## 0.4.1 - 2026-10-15

0.4.0 was tagged but never published: its release build was rejected before it started. 0.4.1 is the first release with those changes; see the 0.4.0 changelog below for what's new.

### For contributors

- **Releases publish again.** `release.yml` now grants the build it calls the `actions: write` permission that the cache cleanup job asks for; without it GitHub rejected the whole release run. The cache cleanup runs only on pushes to main, not during a release.
- **`release.sh` waits for the full build.** It gave up when no required check had appeared after 10 minutes, but the one required check, `ci`, appears only after the platform builds finish, so every release stopped there and needed a rerun. It now waits while the release PR's checks are running, and stops at the first failed one.

## 0.4.0 - 2026-10-15

### License

- **Maleficium is now AGPL-3.0.** New versions are licensed under the GNU Affero General Public License v3.0 instead of Apache 2.0. Using, modifying and sharing the app is unchanged; running a modified version as a network service now requires offering its source to that service's users. Releases up to 0.3.0 stay under Apache 2.0. The built-in templates remain CC0.
- **What ships inside your papers is MIT-0.** The reader, the widget bridge and built-in runtimes, `maleficium-interactive.sty` and the custom-runtime samples and scaffolds are licensed under MIT No Attribution, so an exported paper or a project made with Maleficium carries no licence obligations. The interactive package moves from CC0 to MIT-0 and the runtime samples from MIT to MIT-0, and a custom runtime may now declare `MIT-0`.

### Changes

- **The interactive package comes with the template.** Tools > Install Interactive Package is gone. Every project made from a template already contains `maleficium-interactive.sty` at its root; after that it is an ordinary project file and the project folder wins, as with any package. A `.sty` or `.cls` the TeX bundle does not have is an error that names the file and says to add it to your project folder next to your main file. Nothing is downloaded or installed by the app.
- **Interactive posters are cached in the project.** A model, chart or HTML widget with no `poster=` gets a poster Maleficium renders itself, saved in `.maleficium/posters/` beside the main file when you compile. This is the one place a compile writes into your project. The folder has a README, is safe to delete and may be committed, so the paper compiles with its posters without Maleficium. A widget new in a compile shows its poster in the same compile: the compile renders the missing poster, then runs the engine again before handing back the PDF. Source zips and bundle exports include the cache. `\interactivemodel` takes `camera=`, `size=` and `background=`, and `\interactivechart` takes `scale=`, to shape the poster.
- **Your own HTML widgets need approval.** View > Widgets lists each widget with its status, a diff of what changed since you approved it, Approve and Revoke, and an auto-approval setting that is off by default. An unapproved widget is never rendered, and an agent over MCP can read the status but cannot approve.
- **Preview in Browser and a reflowed reader.** File > Preview in Browser exports the paper as one file and opens it. The bundle's `index.html` is now the paper itself, reflowed from your LaTeX with each widget mounted in place, and `paper.pdf` stays in the bundle as the version of record and a download, not embedded. Anything the conversion could not read, join or find (a macro, a widget, a figure) is listed in the export's warnings. An undefined macro gets one warning per macro name (with its spots and the project-folder hint for its package) instead of one bare count; a package the log says needs shell escape, or a file the bundle lacks, is named as such.
- **Html widgets can declare origins.** `framedomains=` and `resourcedomains=` (or `widget.json`) name the `https` origins one widget may frame or load, for example a YouTube or Vimeo player; see docs/VIDEO-EMBEDS.md. The origins are part of the approval.
- **No QR codes or "Interactive version" marks.** `maleficium-interactive.sty` no longer draws the footer QR code or the one-line mark under each widget: the package adds no links and each widget is just its poster. `\maleficiumsetup` and its `bundleurl=` and `qr=` keys are removed; delete any call to them.

### Fixes

- **Windows compiles on a fresh install.** The bundled engine needed the Visual C++ Redistributable, which a fresh Windows does not have, so every compile failed there. The engine now carries its C runtime, and the build checks that no shipped Windows binary depends on the redistributable.
- **An engine that cannot start says so.** An engine that failed without printing anything, as on that Windows, was reported as "no TeX support files are cached yet and there is no network" even with a working network. The message now gives the engine's exit status, and names a missing DLL on Windows.
- **A finished compile no longer reads as "compile worker lost".** Polling a job after it finished returned the result once, then failed with "compile worker lost" and then reported it as running again. Anything that polled a job twice (an agent plus a live view, or two views) saw a failed or stuck compile. Every poll of a finished job now returns the same final result.
- **A label's snippet lands on its figure.** `snippet` with a `label` (or a line such as `\label` or `\end{figure}` that has no box of its own) came back as the whole page body on the page where the float's text sits, so an agent asking about a figure got the wrong page. It now uses the nearest earlier line that has a placement of its own, which puts the snippet on the figure.
- **Approved widgets run in the Article tab.** The tab loaded the reader inline, so the app window's security policy blocked its script and every widget stayed a poster, with no Approve button, on every platform. The reader now loads from its own address under its own policy, as an exported bundle does in a browser.
- **The first save of a file can be undone.** Revision history kept only what each save wrote, so the text before a file's first save, or an outside edit made since the last revision, was lost. A save now keeps the content it overwrites when history does not already hold it.
- **Opening a project no longer edits it.** Opening or switching to a file counted as an edit, so it autosaved the file, recorded a revision and compiled. Only real edits do now.
- **Saving unchanged text no longer compiles.** Ctrl+S with no edits, or an autosave after an edit was undone, no longer starts an auto-compile.
- **Every file of a runtime is checked.** The widget runtime check skipped any file named README or LICENSE at any depth, so a file such as `lib/README.js` could reach the widget page unchecked. Only the package's own top-level README, licence and metadata are skipped now.
- **? types a question mark.** Pressing ? in the editor or a text field opened Keyboard Shortcuts. It now opens them only when focus is outside text.
- **The Widgets panel drops stale errors.** A read that failed before a project's first compile ("main.tex has no compiled pdf") stayed beside the working listing after the compile succeeded. Each refresh now replaces what the last one reported.
- **The privacy policy says where your data lives.** `PRIVACY.md` lists the app's data and cache folders on Linux, macOS and Windows, says uninstalling keeps them, and that deleting the cache is safe.

### For AI agents

- **Hosts that support MCP Apps show compiles live.** `compile_run` now names a compile dashboard View (`ui://maleficium/compile/v1`): status, the phase reached and files downloaded, the log tail, offline-readiness and missing-dependency findings, the failing source lines, and a Cancel button. It polls only while visible and stops when the compile finishes. Other hosts get the same results as text. `compile_run` also returns the `main_rel` it compiles, and `compile_poll` reports `progress` (the phase, plus files downloaded and failed).

- **Hosts that support MCP Apps show the snippet inline.** The `snippet` tool now names a small View (`ui://maleficium/snippet/v1`): the rendered region of the PDF beside the source lines, with previous/next page, a whole-page toggle, and a refresh when a compile replaces the PDF. It follows the host's light or dark theme and never inverts the page. Hosts without Apps support get the same text and, with `with_image`, the same image as before. A new `snippet_render` tool, hidden from the model, lets the View re-render without a model turn.

- **Every MCP tool declares what it does.** All 32 tools now carry explicit read-only, destructive, idempotent and open-world hints, so hosts and directories can tell a safe read from a write without guessing. A regression test fails if a tool is added without them, and each tool has a handler test. `PRIVACY.md` states that the app and server work locally, and the README links it.

### Templates

- **One look across the built-in templates.** The Resume and CV are redesigned around a shared style: Libertinus type, a violet accent, a two-tone slash that opens every heading, slanted skill chips, and a "Made with Maleficium" footer. Article, Assignment, Book, Letter, Report and the Welcome tour share a matching document style, and Slides has a matching style. Journal Paper keeps plain IEEEtran formatting. Every template ends each page with a small "Made with Maleficium" mark that links to the project; deleting one `\usepackage{maleficium-footer}` line removes it. Each folder carries its own copy of the style files, so a project stays self-contained.

### For contributors

- **The TeX engine is built from source.** Compiling no longer runs a downloaded Tectonic binary. A new crate, `src-tauri/engine`, builds `maleficium-engine` (Tectonic 0.17.0 through its library API, with the same arguments and status lines) and still runs as a killable child of the app and the MCP server. It also links the latexml converter, as groundwork for a reflowed reader. Build it with `sh scripts/build-engine.sh` before `npm run build` or `tauri build`; CI builds it on all four targets, and the old sidecar download script is gone.
- **The engine converts a paper to HTML with no TeX installed.** `maleficium-engine convert` resolves every file latexml asks for from the pinned Tectonic bundle (through a built-in `kpsewhich` mode, also reachable as `maleficium-engine kpsewhich`), generates the TeX Live 2022 kernel dumps at build time (`maleficium-engine dump`, run by `scripts/build-engine.sh` and cached in CI), and writes its stylesheets beside `--out` and never beside the source. It reports a failed post-processing step instead of returning raw XML, and tags each figure with `data-graphic`. The `maleficium-interactive` widgets convert to placeholders that join to the `.mfw` sidecar by order, and `reflow::figures` makes the article's figures self-contained. These are the pieces of the reflowed reader; nothing in the app calls them yet.
- **Sidecar downloads retry.** A single 504 from GitHub no longer fails a CI job: the download is retried four times, and the sha256 pin is still checked.

## 0.3.0 - 2026-09-30

### Fixes

- **Font-tracing noise no longer buries real warnings.** Compiling under XeTeX with font tracing on (for example through libertine.sty) reported dozens of fragment warnings such as `Requested font "nxlmi7" at 7.3pt` and `-> nxlmi7`, one per trace line. Those lines are now recognized as tracing noise and dropped, so the diagnostics list shows the warnings that matter.
- **A flaky macOS package step is hardened.** The Intel dmg bundle intermittently failed inside the bundler after a clean compile, stalling the release: hdiutil's create and detach steps race Spotlight indexing and report "Resource busy", and the bundler swallows the script's output so the log said nothing. `package.sh` now takes Spotlight indexing off CI runners before packaging, and if the bundle still fails it re-runs the bundle step verbose so the log names the failing call.
- **Saving never overwrites an agent's edit.** When another program (such as an AI agent) wrote a file you had open, the app could save your copy over it in the moment before it noticed the change: on autosave, switching or closing a file, or compiling. Every save now checks the file on disk first, and if it changed, you get the usual choice to reload or keep your edits instead.
- **An agent's first compile shows in the preview.** The preview only picked up outside compiles after the app had shown a PDF itself, so a project an agent compiled before you ever did stayed blank. It now shows the PDF as soon as one appears.
- **Ctrl+S says when it can't save.** A manual save refused because the file changed on disk, or one that failed, did nothing visible. It now says so in the status bar and the log.
- **Jumps into another file open that file.** Go to definition, a search or replace hit, and Ctrl+Tab stayed in the file you were in when the target was in a different one, and jumped to a line there instead. They open the target file again.
- **Go to Line works from the editor.** Ctrl+G also opened a stray search panel that took the keyboard, so the line number you typed went nowhere. Now only Go to Line opens, and it centers the line. F3 and Shift+F3 open the app's find bar.

### For AI agents

- **Agents can see how the PDF looks.** The new `snippet` tool finds where a source line, a label, or a page landed in the compiled PDF and returns that page, the region, and the source lines around it. With `with_image: true` it also returns the region as a PNG, so an agent can check a figure's size and placement or a table that overflows. Images are off by default because they cost model context.

- **Agent actions and yours share one event log.** The app and the MCP server now write to the same `events.jsonl`, each line tagged with who did it (`user`, `agent` or `system`), and every MCP tool call is recorded as `mcp.call`. The log is trimmed by rotation instead of being emptied at each launch, so an agent can read what happened before you opened the app.

### For contributors

- **The app's logic lives in the Rust core.** Compiling, saving and trash, main-file detection, the event log, and the file watcher moved into `maleficium-core`, behind one typed operation contract that the app and the MCP server both call. The frontend reaches Tauri only through `*.tauri.ts` adapters, and an eslint rule enforces it.
- **`App.tsx` is smaller.** Pane layout, file switching, saving, the main file, project search and replace, and the window keymap moved into hooks, and the editor, preview and side column into components.
- **The stills harness is Python.** `e2e/stills-run.sh` is now `e2e/stills-run.py`, with the same env vars, states and log checks.
- **A harness records showcase videos.** `e2e/showreel/` drives an agent through the app and cuts the take; the README embeds the result.
- **The playground is generated, not tracked.** `sh scripts/playground.sh` fills an ignored `playground/` with one project per built-in template, the `simple` test fixture (now at `e2e/fixtures/simple`), and the vendored papers.
- **Real papers as fixtures, and a smoke that scores them.** `e2e/fixtures/vendored/` holds real, permissively licensed papers with their provenance. `python3 e2e/papers-run.py` compiles each over the MCP server, lists every diagnostic, and fails only when a paper that should compile error-free stops doing so, or when one that should not starts to.
- **One MCP test client.** The e2e harnesses share `e2e/mcp_client.py` instead of five copies.
- **Building from source has its own section in the README.**

## 0.2.1 - 2026-09-27

### Fixes

- **LaTeX commands are readable in dark themes.** The editor drew commands like `\documentclass` and `\begin` in a dim purple that was hard to read on dark backgrounds. Syntax colors now come from the active theme, and each is adjusted until it meets WCAG AA contrast against the editor background, in every bundled theme.
- **A missing `biber` is named when a compile fails.** A document using biblatex's default biber backend failed with "bundled tectonic failed: No such file or directory", which read as if the app's own engine were missing. It now says biber is not installed and how to switch to `backend=bibtex`, which needs nothing outside the app.

### For contributors

- **Commit hooks fix formatting instead of only reporting it.** `cargo fmt`, `prettier` and `eslint --fix` rewrite the staged files; re-stage them and commit again. The Rust format check now covers every workspace crate, not just the app crate, in the hooks, `npm run check` and CI.

## 0.2.0 - 2026-09-27

Maleficium now builds for macOS and Windows as previews, and its MCP server ships inside the app so AI agents can write and compile LaTeX through it.

### New platforms (preview)

- **macOS** (Apple silicon and Intel, one `.dmg` each) and **Windows** (x86_64, `setup.exe` installer). Both are unsigned: macOS asks you to click **Open Anyway** once, and Windows SmartScreen asks you to confirm. The README has the steps.
- These builds pass automated checks on each platform (install, launch, compile, and the MCP server) but have not yet been tried by a person on a real Mac or Windows PC. Please report anything that goes wrong.

### For AI agents

- **The MCP server ships in every package.** `maleficium --mcp` runs it from the app binary, so AI clients can point at the AppImage itself; Linux packages also install it as `maleficium-mcp`. The README's "Use with an AI agent" section has setup for Claude Code, Claude Desktop, VS Code, and opencode.
- The server now names itself `maleficium` with the app's version when a client connects.
- `diagnostics` now reports undefined references and citations and duplicate labels, on the line that uses or defines them. Before, a document that compiled with `??` in it read as clean.
- `compile_poll` takes `wait_ms` to wait for a running compile instead of being called in a loop.
- A delete without its confirm now says which path to pass back, rather than reporting a mismatch.

### Fixes

- **The log lists undefined references, undefined citations, and duplicate labels after every compile**, each a click away from its line. Before, a document that compiled with `??` in it showed no problems.
- **Compiling no longer fails on a font the engine has not downloaded yet.** Once the engine's cache was filled, a document that first needed another Latin Modern face (a new size or italic, for example) failed with "not loadable" instead of fetching it.
- **Compiling fetches missing font metrics** instead of failing when the engine's cache lacks them.
- The status bar shows the compiled main file instead of the path of the cached PDF.
- Files whose names contain `__` restore correctly from the trash.
- The app and the MCP server now agree on a project's identity and trash, so a delete made by an agent can be undone in the app and the other way round.

### Known limits

- macOS and Windows builds are unsigned previews, less tested than Linux.
- Tectonic is the only engine. Documents that need `biber` or shell escape rely on tools outside the app; the pre-compile check flags them.
- 0.x makes no promise that settings or history carry over between versions.

## 0.1.1 - 2026-09-26

Bug-fix release. If you installed 0.1.0, please update: compiling did not work in the 0.1.0 packages.

### Fixes

- **Compiling works in the installed app.** The 0.1.0 `.deb` and AppImage could not find their bundled TeX engine, so every compile failed with "bundled maleficium-tectonic sidecar missing". SyncTeX was affected the same way.
- **The main file follows the project you open.** Opening a project while another was open (for example, creating one from a template while the welcome project was showing) left the previous project's main file in the editor header.
- **The AppImage no longer opens a blank window on newer distributions** such as Ubuntu 26.04. It carried its own copies of graphics libraries that clash with the system's newer drivers; it now uses the system's.

### Known limits

- Linux x86_64 only. macOS and Windows builds will come in a later release.
- Tectonic is the only engine. Documents that need `biber` or shell escape rely on tools outside the app; the pre-compile check flags them.
- 0.1.x makes no promise that settings or history carry over between versions.

## 0.1.0 - 2026-09-26

First public release, for Linux x86_64 (`.deb` and AppImage).

### Writing and compiling

- Editor and PDF preview side by side, with SyncTeX both ways: double-click a line (or Ctrl+Alt+J) to find it in the PDF, click the PDF to jump back to the source.
- Bundled Tectonic engine, so no TeX install is needed. The first compile downloads its support files; after that, compiles work offline. **Make Available Offline** fetches everything a project needs up front.
- Ctrl+R compiles with the current phase and download count shown live in the status bar, and a running compile can be cancelled. **Auto-Compile on Save** is a toggle.
- Maleficium finds the main file itself; right-click any `.tex` file and pick **Set as Main File** to override it.
- A pre-compile check lists missing packages, fonts, `biber`, and shell escape before the engine fails on them.
- The preview reloads by itself when another process recompiles the PDF, and has zoom and fit-to-width (Ctrl+= / Ctrl+- / Ctrl+0).
- **Export PDF** and **Export Project as Zip** from the File menu.

### Finding your way around

- File tree, document outline with a symbol filter, and go to definition (F12 or Ctrl+click) with hover for labels, citations, macros, and `\input` files.
- Go to File (Ctrl+P), Command Palette (Ctrl+Shift+P), and Go to Line (Ctrl+G).
- Find in file (Ctrl+F) and across the project (Ctrl+Shift+F), including unsaved changes.
- Replace across the project: every change is previewed first, and the whole replace undoes in one step.

### Your files stay yours

- Every save keeps a revision you can restore (Ctrl+H). History, build files, and logs are stored outside your project folder.
- Edits made to open files by other programs are detected; Maleficium holds the save instead of overwriting them.
- No account, telemetry, or auto-updater. The engine's first-compile download is the only network traffic.

### Projects and appearance

- Nine starter templates (CC0), from articles and books to beamer slides and a CV, plus a welcome tour on first launch.
- Save any project as a template, or import a folder as one.
- 18 bundled VS Code color themes, dark and light, with a searchable picker. Dark themes dim the PDF to match.
- Open Recent, with Clear Recents.

### For AI agents

- Every action the app takes is written to a structured JSONL event log that agents can read.
- An MCP server (compile, search, replace, SyncTeX). The 0.1.0 packages already contained it as `maleficium-mcp`, though these notes said otherwise at the time.

### Known limits

- Linux x86_64 only. macOS and Windows builds will come in a later release.
- Tectonic is the only engine. Documents that need `biber` or shell escape rely on tools outside the app; the pre-compile check flags them.
- 0.1.x makes no promise that settings or history carry over between versions.
