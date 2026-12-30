# Privacy policy

Maleficium runs entirely on your machine. There is no account, no server, and no cloud copy. This policy covers the app and its MCP server, which share one core and handle data the same way.

## What stays on your machine

- Your projects stay in your own folders. The app never writes build files, history, or logs into them.
- Compiling a paper lets it read and write files with your permissions, inside its project or outside it. Compile only papers you trust. We check the templates and examples that come with Maleficium.
- Everything else the app keeps lives in your system's app-data and cache folders, outside your projects: build outputs, revision history, the trash, a log of what Maleficium did, the browser-preview copy of a paper bundle, what the window remembers (theme, layout, recent projects; on macOS in `~/Library/WebKit/<app id>`), and a list of up to 1,000 projects you, an agent or an export opened, with their paths and main files.
- The log, `maleficium-log/log.jsonl` in the app-data folder, has a line for each start, crash, project opened or closed, agent connected, file saved or changed, compile and export. A line names files, folders and errors. It never copies a file's text on purpose, but a compile's line holds TeX's own errors and warnings, and the line of an export that failed holds the converter's error. Both can quote a few words of the paper. Once the log is past 5 MB it becomes `log.1.jsonl`, in place of the one before. Both stay on your machine, and you can delete them whenever Maleficium is not running.
- Those folders are named after the app id, `io.github.wahahayes.maleficium`:

  | OS | App data (history, logs) | Cache (build outputs) |
  | --- | --- | --- |
  | Linux | `~/.local/share/<app id>` (or `$XDG_DATA_HOME`) | `~/.cache/<app id>` (or `$XDG_CACHE_HOME`) |
  | macOS | `~/Library/Application Support/<app id>` | `~/Library/Caches/<app id>` |
  | Windows | `%APPDATA%\<app id>` | `%LOCALAPPDATA%\<app id>` |

- The TeX files are in a folder of their own, `maleficium-tex`, about 3.1 GB: on Linux in `~/.local/share` (or `$XDG_DATA_HOME`), on macOS in `~/Library/Application Support`, on Windows in `%LOCALAPPDATA%`. **Help > Remove TeX Files** deletes them.
- Uninstalling keeps these folders, so your history survives a reinstall. To remove everything, delete them after uninstalling, and on macOS `~/Library/WebKit/<app id>` too. Deleting the cache or the TeX files is always safe: the next compile makes the cache again, and downloads the TeX files again.

- There is no telemetry and no auto-updater. The app never reports usage, contents, or diagnostics anywhere.

## Network

The app itself uses the network only to download the TeX files, about 1.5 GB, from Maleficium's releases on GitHub. It starts when you choose **Download** or **Compile**, or with an agent's or the command line's first compile or converted page. After that everything works offline, until a new version of Maleficium comes with newer TeX files.

A paper's widgets are code its author wrote, and they may contact other sites. This holds in the app's Article tab, in Preview in Browser and in exported paper bundles. A widget runs without asking, may load from any site and may send it what the widget holds. A site it contacts sees your IP address and browser. The app does not limit this or list the sites ([details](docs/INTERACTIVE-PAPERS.md#what-a-widget-may-load)). Open only papers you trust.

The same holds for the page around the widgets: a paper can put its own HTML, scripts and stylesheet on it, and the app takes nothing out. On a website, a script of the page has the rights of the site, while a widget's has not. Publish only papers you trust.

An export copies every file the paper and its widgets' pages name into the page, from outside the project and hidden files too, without a warning. Anyone you give the page to can read them.

## The MCP server

- It speaks over stdio, runs only when your agent starts it, and needs no network beyond the download of the TeX files.
- The MCP server starts the app, without a window, when your agent makes a call and it is not open. It passes your agent's messages to the app, and the agent works in the session your window shows. The app listens for this on a local socket, never on the network: on Linux and macOS the file `app.sock` in the app's data folder, and on Windows a named pipe. It refuses every other account. Any program that runs as you can connect to it, as it can start the MCP server itself. That includes a program in a sandbox or a container that sees your home folder: it can reach the running app, and with it any folder your account can read. Where the app cannot be started, as with no display, the agent has a session of its own in the MCP server's process.
- The app keeps running without its window while an agent is connected, and ends 10 seconds after the last one leaves. To end it sooner, open Maleficium and choose **File > Quit**, whoever is connected. An agent that goes on after that starts it again.
- In the app's session an agent can also read the paths of your open projects, the names of the other agents, and text you have not saved, through its structure and search tools and the preview of a replace.
- An agent can open any folder your account can read as a project, and the id it gets still works in later sessions. Its file, search and replace calls work inside the project they name, and refuse paths that leave it. A compile reads and writes whatever files the paper names, and making its web page reads the files the paper and its widgets' pages name and puts them in the page.
- Its tools change an open project by replacing text (previewed, with one-step undo), by moving a file to the trash (with restore), and by adding `maleficium-interactive.sty` beside a main file that lacks it. An export or a new project is written where the agent says, another project included. An export can go anywhere outside the project it exports, and replaces a file or an earlier export only when the agent asks it to overwrite.
- What it changes, compiles and exports is in the same log, marked as the agent's. The agent can read the entries of its session, which in the app's session are yours and the other agents' too.

Questions about this policy: open an issue on the Maleficium repository.
