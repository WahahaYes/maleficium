# Checks before a release

What nobody has tested by the time the packages are built. Do these once per release, on Linux with the `.deb` that CI built, and start the AppImage once too. The names are those of the entries in [BEHAVIORS.md](BEHAVIORS.md). CI builds the packages for Windows and macOS, starts them and runs the tests of the service there; the window is not tested on either.

## The package

Use a new user account, or a computer without TeX.

- `installs-with-nothing-else`: install the package and start the app from the desktop's launcher. It opens the welcome project and asks to download the TeX files. Quit, and start it from a terminal as `DISPLAY= WAYLAND_DISPLAY= maleficium`: it says why it cannot start.
- `tex-files-download-once`: choose Later, and nothing is downloaded. Compile, stop the download halfway by quitting, and compile again: it goes on from there. Then turn the network off, and a compile still works.
- `workspace-comes-back`: open another project, change the width of the panes, the theme (**View › Theme**), and the text size and page dimming (**View › Settings…**), quit and start again. All of it is back, and every part of the window can be read in both themes.
- `update-offers-restart`: install another build over the open app. A notice offers a restart, saving still works, and Restart opens the new one.
- `uninstall-keeps-the-authors-files`: uninstall. The projects are still there.

## The window

- `text-is-saved-by-itself`: make a file of the project read-only, type in it, and choose **File › Quit**. The app asks whether to close without saving. Escape and Stay keep the window and the text. Only Close Without Saving ends the app.
- `editor-finds-what-is-typed`: find and replace one word in a file, open a file by part of its name (Ctrl+P), and run a command from the palette (Ctrl+Shift+P).
- `math-preview-shows-formula`: put the caret in a formula that uses a macro of the project. It is shown rendered above the line, and Escape hides it.
- `compile-on-save-can-be-off`: turn **Tools › Auto-Compile on Save** off and save. Nothing compiles, also after a restart.
- `pdf-shows-latest-compile`: zoom a paper with pictures, scroll, and compile. The place stays and nothing flashes. Click the page to jump to the source, and copy a line of it.
- `export-asks-before-replacing`: export the PDF, a zip and the paper bundle through the file dialogs, twice each. The second time asks first.

## The exported page

- `page-helps-the-reader`: read a long paper in a browser, in a wide and a narrow window. The contents list marks the current section, and a citation shows its reference in place.
- `page-reads-without-scripts`: print it to a PDF. Each widget is its poster.
- `preview-follows-compiles`: keep the Article tab open, scroll, and compile. The new text is there and the place stays. Change the theme, and the page follows.

## Agents and closing

[MCP.md](MCP.md) says how to connect an agent.

- `agent-starts-the-app`: with the app closed, ask an agent to compile a paper. The app runs without a window.
- `closing-the-window-keeps-agents-working`: with the agent connected, start the app: its window shows the same session. Close it, and the agent goes on. **File › Quit** ends everything.

## The network

- `network-only-when-asked`: with the TeX files in place, write, compile and export a paper without widgets while `sudo ss -tunp | grep maleficium` runs every few seconds. It shows no connection to another computer.
