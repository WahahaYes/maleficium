# Privacy policy

Maleficium runs entirely on your machine. There is no account, no server, and no cloud copy. This policy covers the app and its MCP server, which share one core and handle data the same way.

## What stays on your machine

- Your projects stay in your own folders. The app never writes build files, history, or logs into them.
- Compiling a paper lets it read and write files with your permissions, inside its project or outside it. Compile only papers you trust. We check the templates and examples that come with Maleficium.
- Everything else the app keeps lives in your system's app-data and cache folders, outside your projects: build outputs, revision history, the trash, the structured event log (rotated, so only recent lines remain), and the browser-preview copy of a paper bundle.
- Those folders are named after the app id, `io.github.wahahayes.maleficium`:

  | OS | App data (history, logs) | Cache (TeX support files, build outputs) |
  | --- | --- | --- |
  | Linux | `~/.local/share/<app id>` (or `$XDG_DATA_HOME`) | `~/.cache/<app id>` (or `$XDG_CACHE_HOME`) |
  | macOS | `~/Library/Application Support/<app id>` | `~/Library/Caches/<app id>` |
  | Windows | `%APPDATA%\<app id>` | `%LOCALAPPDATA%\<app id>` |

  Uninstalling keeps both, so your history survives a reinstall. To remove everything, delete them after uninstalling. Deleting the cache is always safe: the TeX support files download again on the next online compile.

- There is no telemetry and no auto-updater. The app never reports usage, contents, or diagnostics anywhere.

## Network

The only network traffic the app makes is the bundled Tectonic engine downloading TeX support files it has not cached: on the first compile, and later only to fill cache gaps while the machine is online. After that everything works offline.

A paper's widgets are code its author wrote. In the app's Article tab they have no network: the page's own policy refuses their requests, the app's window sends what the policy does not cover to a proxy address that nothing serves, and WebRTC is removed. This is tested on Linux. macOS and Windows have the same settings, untested ([limits](docs/INTERACTIVE-PAPERS.md#limits)). Preview in Browser and exported paper bundles open in a browser, outside the app, where a widget may load from any site and send it what the widget holds; a site it contacts sees the reader's IP address and browser. The app does not limit this or list the sites ([details](docs/INTERACTIVE-PAPERS.md#what-a-widget-may-load)).

## The MCP server

- It speaks over stdio, runs only when your agent starts it, and needs no network beyond the engine download.
- Its file, search and replace calls work only inside the project folders its agent grants for the session, and refuse paths that leave them. A compile reads and writes whatever files the paper names, and making its web page reads them.
- Its tools change a granted project by replacing text (previewed, with one-step undo), by moving a file to the trash (with restore), and by adding `maleficium-interactive.sty` beside a main file that lacks it. An export or a new project is written where the agent says, another project included. An export can go anywhere outside the project it exports, and replaces a file or an earlier export only when the agent asks it to overwrite.
- Every tool call is appended to the same event log, marked as the agent's, so the log shows what the agent did.

Questions about this policy: open an issue on the Maleficium repository.
