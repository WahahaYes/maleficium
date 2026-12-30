# Behaviors

What Maleficium promises to the people and agents who write with it. Each entry has a name, one scenario, and what it costs when it breaks and nobody notices:

- **lost work**: text or files are gone or replaced, or something acts without the author's say.
- **wrong output**: a PDF, a page, an export or an answer differs from what the source says.
- **an annoyance**: the author sees it and can go on.

Each entry names the tests that prove it, or [RELEASE-CHECKS.md](RELEASE-CHECKS.md), whose checks are done by hand before a release. The costliest entries of each area come first. An entry holds for the window, agents and the command line alike, unless it names one of them.

## Text and files

### `save-refuses-changed-file`

**Scenario:** Given a file that changed on disk after it was last read, when someone saves over it, then the save is refused and the file on disk stays as it is.

**Cost:** lost work

**Proved by:** `crates/mfw-service/tests/service/files.rs`

### `outside-change-asks-over-unsaved-text`

**Scenario:** Given an open file, when another program changes it on disk, then a file without unsaved text shows the new text, and one with unsaved text asks whether to keep the edits or reload, and writes nothing until the author answers.

**Cost:** lost work

**Proved by:** `e2e/window.spec.ts`

### `text-is-saved-by-itself`

**Scenario:** Given unsaved text, when the author stops typing for a moment, presses the save key, switches files, closes the tab, opens another project or closes the window, then the text is on disk. When it cannot be saved the file stays open and unsaved, and the window closes only if the author confirms closing without saving.

**Cost:** lost work

**Proved by:** `e2e/window.spec.ts`, `docs/RELEASE-CHECKS.md`

### `failed-save-keeps-both-texts`

**Scenario:** Given a file that cannot be written, when it is saved, then the author is told why, the file on disk keeps its earlier text, and the editor keeps the unsaved text.

**Cost:** lost work

**Proved by:** `crates/mfw-service/tests/service/files.rs`, `e2e/window.spec.ts`

### `file-operations-keep-unsaved-text`

**Scenario:** Given unsaved text in any open file, when a file is created, renamed, deleted, restored or replaced, then no open file loses its unsaved text. An operation that would drop it is refused or saves it first.

**Cost:** lost work

**Proved by:** `crates/mfw-service/tests/service/files.rs`, `e2e/window.spec.ts`

### `names-are-never-overwritten`

**Scenario:** Given a file with some name, when another file is created, renamed or restored to that name, then the operation is refused and both files stay as they are.

**Cost:** lost work

**Proved by:** `crates/mfw-service/tests/service/files.rs`

### `files-keep-links-and-permissions`

**Scenario:** Given a source file that is a link or has its own permissions, when it is saved, then the link still points to the same file, that file has the new text, and its permissions are unchanged.

**Cost:** lost work

**Proved by:** `crates/mfw-service/tests/service/files.rs`

### `save-changes-only-the-edits`

**Scenario:** Given a text file, when the author edits and saves it, then only the edited text differs on disk, line endings included. A file that is not text, or is too large for the editor, is shown or named, and opening it never changes it.

**Cost:** lost work

**Proved by:** `e2e/window.spec.ts`

### `project-folder-stays-clean`

**Scenario:** Given a project folder, when the author opens it, writes, compiles and previews, then the only files that change in it are the ones the author changed. Build output, history and logs are kept elsewhere.

**Cost:** an annoyance

**Proved by:** `crates/mfw-service/tests/service/files.rs`

### `rename-carries-open-file`

**Scenario:** Given an open file, when it is renamed, then its tab, its history and the choice of main file follow the new name. A rename that changes only letter case also works.

**Cost:** an annoyance

**Proved by:** `crates/mfw-service/tests/service/files.rs`, `crates/mfw-service/tests/service/history.rs`

### `tree-follows-disk`

**Scenario:** Given an open project, when files are added, renamed or removed by the author, an agent or another program, then the file tree shows the sources that are there, without build output.

**Cost:** an annoyance

**Proved by:** `crates/mfw-service/tests/service/files.rs`

## History and undo

### `delete-can-be-undone`

**Scenario:** Given a deleted file, when the author chooses to undo the delete, also after a restart, then it is back at its place with the text it had, unsaved text included.

**Cost:** lost work

**Proved by:** `crates/mfw-service/tests/service/history.rs`

### `saves-are-kept-as-revisions`

**Scenario:** Given a text file up to 2 MB, when it is saved or replaced by the author or an agent, then its history holds the text from before and after. Only the oldest revisions are dropped once the file or the project reaches its limit.

**Cost:** lost work

**Proved by:** `crates/mfw-service/tests/service/history.rs`

### `restore-writes-only-the-listed-file`

**Scenario:** Given the history of one file, when the author restores a revision, then that file and no other gets the old text, whichever file the editor shows. The replaced text, unsaved text included, becomes a revision.

**Cost:** lost work

**Proved by:** `e2e/window.spec.ts`

### `undo-stays-in-its-file`

**Scenario:** Given edits in several open files, when the author presses undo in one, then only that file's own edits are undone, also after switching away and back.

**Cost:** lost work

**Proved by:** `e2e/window.spec.ts`

### `agent-delete-needs-confirmation`

**Scenario:** Given an agent that deletes, when its call does not confirm the delete or names a folder, then nothing is deleted and the answer says why.

**Cost:** lost work

**Proved by:** `crates/mfw-service/tests/service/files.rs`

## Search, replace and navigation

### `replace-applies-and-undoes-as-one`

**Scenario:** Given a previewed replacement across the project, when it is applied, then exactly the previewed matches change, and no file changes when one of them differs from the preview or cannot be written. Undoing it puts every file back at once and names any it left alone.

**Cost:** lost work

**Proved by:** `crates/mfw-service/tests/service/history.rs`

### `search-finds-every-match`

**Scenario:** Given a project with unsaved text, when someone searches it with letter case, whole words or a regular expression, then every match in the text files up to 2 MB, as they are now, is listed with its file and line, or counted when there are too many to list. Opening one selects it in the editor.

**Cost:** wrong output

**Proved by:** `crates/mfw-service/tests/service/search.rs`

### `structure-matches-source`

**Scenario:** Given a paper split over several files, when someone asks for its outline, labels, citations or included files, or goes to the definition of a label, citation, macro or included file, then the answer names what the current text holds, with the right file and line, or says there is none.

**Cost:** wrong output

**Proved by:** `crates/mfw-service/tests/service/search.rs`

### `editor-finds-what-is-typed`

**Scenario:** Given part of a text, a file name or a command, when the author types it in the find bar, the file finder or the command palette, then the matches are shown, and only the one picked is replaced, opened or run.

**Cost:** an annoyance

**Proved by:** `docs/RELEASE-CHECKS.md`

### `math-preview-shows-formula`

**Scenario:** Given the caret in a formula, when the author looks above it, then the formula is shown rendered with the project's own macros, and Escape hides it.

**Cost:** an annoyance

**Proved by:** `docs/RELEASE-CHECKS.md`

## Main file and compiling

### `clean-removes-only-build-output`

**Scenario:** Given a compiled paper, when its build output is cleaned, then the output is gone, the sources and the output of the paper beside it are untouched, and the next compile works. It is refused while a compile or an export that someone asked for runs, but not for the page that the app makes by itself.

**Cost:** lost work

**Proved by:** `crates/mfw-service/tests/service/compile.rs`

### `tex-files-can-be-removed`

**Scenario:** Given downloaded TeX files, when the author removes them after seeing their size, then the space is free and the next compile downloads them again. A folder of TeX files the user named is never removed, and removal is refused during a compile.

**Cost:** lost work

**Proved by:** `crates/mfw-service/tests/service/compile.rs`

### `compile-builds-the-saved-paper`

**Scenario:** Given a paper with unsaved edits, when the author compiles it, then the edits are saved and the PDF shows them. An agent's compile reads the saved files and names the ones with unsaved text.

**Cost:** wrong output

**Proved by:** `crates/mfw-service/tests/service/compile.rs`, `e2e/window.spec.ts`

### `one-main-file-for-everyone`

**Scenario:** Given a project, when the window and an agent ask for its main file, then both get the same one: the author's choice, also in later sessions, or else the one that a root comment or a document class points to. Compiling another file by hand does not change it.

**Cost:** wrong output

**Proved by:** `crates/mfw-service/tests/service/compile.rs`

### `failed-compile-keeps-last-pdf`

**Scenario:** Given a paper that compiled before, when a compile fails or is cancelled, then the last good PDF stays in view and the compile is shown as failed or cancelled.

**Cost:** wrong output

**Proved by:** `crates/mfw-service/tests/service/compile.rs`, `crates/mfw-service/tests/service/export.rs`

### `queued-compile-reads-latest-text`

**Scenario:** Given a compile that is running, when the text is saved and a compile is asked for again, even right after one was cancelled, then a compile that starts after the save follows, and the PDF ends with the latest text.

**Cost:** wrong output

**Proved by:** `crates/mfw-service/tests/service/compile.rs`

### `problems-name-file-and-line`

**Scenario:** Given a paper with an error, an undefined reference, an undefined citation or a duplicate label, when it compiles, then each problem is listed once with its file and line, included files too, errors first, or counted beyond the first hundred, and choosing one goes there.

**Cost:** wrong output

**Proved by:** `crates/mfw-service/tests/service/compile.rs`

### `missing-dependency-is-named`

**Scenario:** Given a paper that needs a package, a font or a program that is not there, when it compiles, then the problem list names what is missing, and a paper that can compile without it still does.

**Cost:** wrong output

**Proved by:** `crates/mfw-service/tests/service/compile.rs`

### `cancel-stops-the-compile`

**Scenario:** Given a running compile, when it is cancelled or runs past its time limit, then the engine stops, the reason is shown, and the next compile can start.

**Cost:** an annoyance

**Proved by:** `crates/mfw-service/tests/service/compile.rs`

### `compile-on-save-can-be-off`

**Scenario:** Given the setting to compile on save, when a file is saved, then the paper compiles if the setting is on and does not if it is off, also after a restart.

**Cost:** an annoyance

**Proved by:** `docs/RELEASE-CHECKS.md`

### `tex-files-download-once`

**Scenario:** Given a computer without the TeX files, when a project with a main file is open, then the window offers to download them once. Only that yes, a compile the author asks for, or an agent's or the command line's compile or export starts the download. A stopped download goes on where it was, and later compiles work without a network.

**Cost:** an annoyance

**Proved by:** `docs/RELEASE-CHECKS.md`

## PDF

### `pdf-shows-latest-compile`

**Scenario:** Given a PDF that the author has scrolled, paged and zoomed, when a compile by the author or an agent succeeds, then the new PDF is shown sharp, at the same place and zoom, and the page number shown is the page that shows most of itself.

**Cost:** wrong output

**Proved by:** `e2e/window.spec.ts`

### `jump-between-source-and-pdf`

**Scenario:** Given a compiled paper, when the author double-clicks in the source or the PDF, or an agent asks for the matching place, then the answer is that place, included files too.

**Cost:** an annoyance

**Proved by:** `crates/mfw-service/tests/service/search.rs`

## Exporting

### `export-asks-before-replacing`

**Scenario:** Given something at the chosen destination, when a PDF, zip or web page is exported there, then it is replaced only after an explicit yes, and a folder only when it is an earlier export of Maleficium. A destination inside the project is refused.

**Cost:** lost work

**Proved by:** `crates/mfw-service/tests/service/export.rs`

### `failed-export-keeps-the-earlier-one`

**Scenario:** Given an earlier export at the destination, when a new export fails or is cancelled, then the earlier one is still whole.

**Cost:** lost work

**Proved by:** `crates/mfw-service/tests/service/export.rs`

### `pdf-export-is-the-compiled-pdf`

**Scenario:** Given a compiled paper, when its PDF is exported, then the file is the PDF of the last compile that succeeded, with a warning when a later compile failed, for whatever reason. A web page asked for after a compile holds the PDF of that one. Dimmed pages in the window never change it.

**Cost:** wrong output

**Proved by:** `crates/mfw-service/tests/service/export.rs`

### `zip-holds-current-sources`

**Scenario:** Given a project with unsaved text, when the author exports it as a zip, then the zip holds the project's own source files that the file tree shows with that text, links left out, and no build output.

**Cost:** wrong output

**Proved by:** `crates/mfw-service/tests/service/export.rs`

### `page-export-reports-what-it-lost`

**Scenario:** Given a paper with a picture, a command or a widget file that the page cannot carry, when the page is exported, then the export lists a warning that names it, and the page shows a placeholder or the raw LaTeX in place of a picture or command. When the page cannot tell where each widget goes, a warning says why and they are all at its end.

**Cost:** wrong output

**Proved by:** `crates/mfw-service/tests/service/export.rs`

### `page-export-repeats-exactly`

**Scenario:** Given the same sources and the same fixed date, when the page is exported twice, then both folders have the same bytes. A paper that loads hyperxmp is excepted.

**Cost:** an annoyance

**Proved by:** `src-tauri/tests/program.rs`

## Interactive papers

### `widget-in-pdf-shows-poster`

**Scenario:** Given a widget in a paper, when the paper compiles, then the PDF shows its poster within the size asked for. Without a usable poster it shows a labelled box of that size, and a warning says why.

**Cost:** wrong output

**Proved by:** `crates/mfw-service/tests/service/papers.rs`

### `wrong-option-stops-compile`

**Scenario:** Given an unknown option or value for a widget or for the page, when the paper compiles, then the compile stops at that line and names the valid ones or the rule. A wrong size stops it at that line with TeX's own error.

**Cost:** wrong output

**Proved by:** `crates/mfw-service/tests/service/papers.rs`

### `page-options-shape-the-page`

**Scenario:** Given a paper that sets the page's contents list, width, PDF link, description or language, when it is exported, then the page follows each one and the PDF is unchanged.

**Cost:** wrong output

**Proved by:** `e2e/paper.spec.ts`

### `widget-problems-are-warned`

**Scenario:** Given a widget without alternative text, when the paper compiles, then a warning names it. Given a file in a widget's folder that its page never names, when the page is exported, then a warning names the folder and the file.

**Cost:** wrong output

**Proved by:** `crates/mfw-service/tests/service/papers.rs`

### `missing-package-can-be-added`

**Scenario:** Given a paper that lacks the interactive package, when the author chooses to add it, then it is placed beside the main file and the paper compiles again. A copy already there is never replaced, and one too old for the app stops the export with a message.

**Cost:** an annoyance

**Proved by:** `crates/mfw-service/tests/service/papers.rs`

## The exported page

### `widget-cannot-act-as-the-site`

**Scenario:** Given a published page, when one of its widgets runs, in the page or at its own address, then it cannot read or change the page around it or the site's stored data.

**Cost:** lost work

**Proved by:** `e2e/page.spec.ts`

### `page-keeps-its-authors-html`

**Scenario:** Given a paper whose converter binding, links or stylesheet hold HTML, scripts and addresses of other sites, when it is exported, then the page has them as written, the stylesheet's own files are inlined, and a file that is missing is named in a warning.

**Cost:** wrong output

**Proved by:** `crates/mfw-service/tests/service/export.rs`

### `page-carries-the-paper`

**Scenario:** Given a paper with sections, math, figures, tables, citations, footnotes and cross-references, when it is exported, then the page holds all of them with the numbers of the PDF, and each link leads to its target.

**Cost:** wrong output

**Proved by:** `e2e/paper.spec.ts`

### `widget-runs-with-its-files-and-options`

**Scenario:** Given a widget folder with scripts, styles, data and options, when a reader comes to it on the page, then it runs with the files its page names and the options of that figure, and an https site it asks to show appears inside it.

**Cost:** wrong output

**Proved by:** `e2e/page.spec.ts`

### `page-stands-alone`

**Scenario:** Given an exported folder, when it is opened from disk without a network or from any address of a website, then the text, figures and widgets are all there. Only what a widget itself loads from the network is missing.

**Cost:** wrong output

**Proved by:** `e2e/page.spec.ts`

### `page-reads-without-scripts`

**Scenario:** Given a page with widgets, when it is read with scripts off or printed, then the whole text is there and each widget shows its poster.

**Cost:** wrong output

**Proved by:** `e2e/page.spec.ts`

### `page-host-hooks-are-stable`

**Scenario:** Given a website that reads an exported page, when it looks for the documented title, main part, generator, description, language and class names, then it finds them, and the page's own style rules do not reach the site around it.

**Cost:** wrong output

**Proved by:** `e2e/paper.spec.ts`, `e2e/page.spec.ts`

### `page-takes-author-style`

**Scenario:** Given a paper with its own fonts, its own page colour behind figures and a stylesheet that sets the documented theme values, when the page is in light or dark mode, by the reader's switch, the site around it or the app's theme, then the page and its running widgets show those values in that mode, and the reader's choice is kept.

**Cost:** wrong output

**Proved by:** `e2e/page.spec.ts`

### `widget-fits-its-content`

**Scenario:** Given a running widget, when its content grows or shrinks, then its frame takes the new height and the text the reader is on stays in place.

**Cost:** an annoyance

**Proved by:** `e2e/page.spec.ts`

### `page-helps-the-reader`

**Scenario:** Given a long page, when the reader uses the contents list, a citation or a footnote, then the list shows the current section, the citation shows its reference in place, and the page can be read on a narrow screen.

**Cost:** an annoyance

**Proved by:** `docs/RELEASE-CHECKS.md`

## Preview in the app and the browser

### `previewed-page-cannot-reach-the-app`

**Scenario:** Given the page in the Article tab, when the page or one of its widgets runs any script, then it cannot call the app, and it gets no file outside the page's own folder.

**Cost:** lost work

**Proved by:** `e2e/window.spec.ts`

### `preview-is-the-exported-page`

**Scenario:** Given a compiled paper, when it is shown in the Article tab, opened in the browser from there and exported, then all three show the same text, figures and widgets.

**Cost:** wrong output

**Proved by:** `crates/mfw-service/tests/service/export.rs`

### `preview-follows-compiles`

**Scenario:** Given the page open in the Article tab or the browser, when a compile succeeds, then the page shows the new text and any changed widget, and keeps the reader's place. A failed compile leaves the page as it was.

**Cost:** wrong output

**Proved by:** `e2e/page.spec.ts`

## Agents

### `agent-stays-in-the-project`

**Scenario:** Given an agent with a project open, when a call names a project file outside it, by `..`, an absolute path or a link that leads out, then the call is refused and nothing outside is read or changed. Deleting such a link removes only the link.

**Cost:** lost work

**Proved by:** `crates/mfw-service/tests/service/files.rs`

### `agents-share-the-open-project`

**Scenario:** Given a project open in the window, when an agent edits or compiles it, then the window shows the result and the log says an agent did it. The agent sees the author's unsaved text in searches.

**Cost:** wrong output

**Proved by:** `crates/mfw-service/tests/service/files.rs`

### `agent-calls-answer-truthfully`

**Scenario:** Given any agent tool, when a call cannot do what it asked, then the answer is an error with the reason and never reads as a success. An unknown field is refused, and the tools describe their own fields.

**Cost:** wrong output

**Proved by:** `src-tauri/tests/program.rs`

### `agent-waits-for-long-work`

**Scenario:** Given a compile or export that an agent started, when the agent asks for it again, then it gets the state, the problems and the result, also when the work outlasts one call.

**Cost:** wrong output

**Proved by:** `crates/mfw-service/tests/service/compile.rs`

### `agent-starts-the-app`

**Scenario:** Given no open app, when an agent makes its first call, then the app starts without a window, or the agent gets a session of its own that says why it cannot. When the app quits during a call, the call is answered with an error that says to retry, and the next call starts the app again.

**Cost:** an annoyance

**Proved by:** `src-tauri/tests/program.rs`

## Command line

### `command-export-reports-by-exit-code`

**Scenario:** Given a build server without a display, when it exports a project's page from the command line, then the exit code tells success, a failed export, a wrong command and denied warnings apart, and the error output gives the reason and one line for each warning.

**Cost:** wrong output

**Proved by:** `src-tauri/tests/program.rs`

## Window, notices and settings

### `keys-reach-only-what-is-in-front`

**Scenario:** Given an open dialog or menu, or a command that cannot run now, when the author presses keys, then nothing behind the dialog changes and the greyed-out command does not run.

**Cost:** lost work

**Proved by:** `e2e/window.spec.ts`

### `failure-stays-in-view`

**Scenario:** Given something the author asked for, when it fails or ends with warnings, then a notice or the status bar says what happened until the author has dealt with it, and the log keeps it.

**Cost:** wrong output

**Proved by:** `e2e/window.spec.ts`

### `workspace-comes-back`

**Scenario:** Given an open project and chosen panes, sizes, theme, text size and page dimming, when the app is started again, then the project and the choices are back, and every part of the window is readable in the theme. Without a last project the welcome project opens.

**Cost:** an annoyance

**Proved by:** `docs/RELEASE-CHECKS.md`

## Templates

### `template-starts-a-project`

**Scenario:** Given a template, when a project is made from it in a new or empty folder, then it has the interactive package and compiles without an error. A folder that holds files is refused.

**Cost:** lost work

**Proved by:** `crates/mfw-service/tests/service/papers.rs`

## Install, start, update and quit

### `uninstall-keeps-the-authors-files`

**Scenario:** Given an installed app, when it is uninstalled, then the author's projects are untouched.

**Cost:** lost work

**Proved by:** `docs/RELEASE-CHECKS.md`

### `network-only-when-asked`

**Scenario:** Given the app in use, when the author writes, compiles and exports, then the app contacts no server, except to download the TeX files once someone asks for them or for a first compile. A paper's own widgets may.

**Cost:** lost work

**Proved by:** `docs/RELEASE-CHECKS.md`

### `update-offers-restart`

**Scenario:** Given an open app that was replaced by another version, when the author goes on, then text can still be saved, a notice offers a restart, and no compile runs with parts of two versions.

**Cost:** wrong output

**Proved by:** `crates/mfw-service/tests/service/compile.rs`, `docs/RELEASE-CHECKS.md`

### `quit-leaves-nothing-running`

**Scenario:** Given a running compile, when the app quits, crashes or is killed, then no engine keeps running and the project compiles at the next start.

**Cost:** an annoyance

**Proved by:** `src-tauri/tests/program.rs`

### `closing-the-window-keeps-agents-working`

**Scenario:** Given connected agents, when the author closes the window, then the agents' work goes on, and a new launch shows the window of the same app. The app ends by itself soon after its last user leaves, and a quit from the menu ends everything at once.

**Cost:** an annoyance

**Proved by:** `src-tauri/tests/program.rs`

### `installs-with-nothing-else`

**Scenario:** Given a computer without TeX or developer tools, when the package for Linux, macOS or Windows is installed, then the app starts and compiles a template once the TeX files are downloaded. An app that cannot start says why.

**Cost:** an annoyance

**Proved by:** `docs/RELEASE-CHECKS.md`
