# MCP server

Maleficium includes a local [MCP](https://modelcontextprotocol.io) server that speaks over stdio. It is the app binary with `--mcp`. It runs only when your agent starts it, and works in the session of the app, which it starts when it is not open. [PRIVACY.md](../PRIVACY.md) covers what it reads, writes, and sends.

## The command

| Install  | Command                                                                       |
| -------- | ----------------------------------------------------------------------------- |
| `.deb`   | `/usr/bin/maleficium --mcp`                                                   |
| AppImage | `/path/to/Maleficium_<version>_amd64.AppImage --mcp`                          |
| macOS    | `/Applications/Maleficium.app/Contents/MacOS/maleficium --mcp`                |
| Windows  | `%LOCALAPPDATA%\Maleficium\Maleficium.exe --mcp` (the default install folder) |

For the AppImage, point at the file itself: its mount point changes on every run. The examples below use the `.deb` path.

## Clients

**Claude Code:**

```sh
claude mcp add maleficium -- /usr/bin/maleficium --mcp
```

**Claude Desktop** (`claude_desktop_config.json`):

```json
{
  "mcpServers": {
    "maleficium": { "command": "/usr/bin/maleficium", "args": ["--mcp"] }
  }
}
```

**VS Code** (`.vscode/mcp.json`, or **MCP: Add Server** in the Command Palette):

```json
{
  "servers": {
    "maleficium": { "type": "stdio", "command": "/usr/bin/maleficium", "args": ["--mcp"] }
  }
}
```

**opencode** (`opencode.json`, or `opencode mcp add maleficium -- /usr/bin/maleficium --mcp`):

```json
{
  "mcp": {
    "servers": {
      "maleficium": { "type": "local", "command": ["/usr/bin/maleficium", "--mcp"] }
    }
  }
}
```

## What an agent can do

The server uses the same core as the editor. It has 11 tools, and each takes an `action`:

| Tool | Actions | What it does |
| --- | --- | --- |
| `session` | `grant`, `info`, `log` | Opens a project folder, whose `rootId` the other tools take, and tells what the session did |
| `file` | `read`, `list` | Reads a file, or lists one folder |
| `file_mutate` | `delete`, `undo` | Moves a file to the app's trash, and brings it back |
| `paper` | `start`, `poll`, `cancel`, `output` | Compiles, and reads the errors, the log and the PDF's path |
| `structure` | `outline`, `file_graph`, `labels_refs`, `citations`, `definition`, `document_structure` | Reads what a document holds, without compiling it |
| `search` | `search`, `find_files` | Finds text, or a file by name |
| `replace` | `preview`, `apply`, `undo` | Replaces text across the project |
| `sync` | `forward`, `inverse` | Maps a source line to its PDF page, and a point on a page to its source line |
| `scaffold` | `list`, `create`, `add_interactive_package` | Makes a project from a template, and adds the package for interactive figures |
| `export_write` | `pdf`, `zip`, `bundle`, `preview` | Writes a PDF, the sources or a web page outside the project |
| `describe` | takes `tool`, and an optional `action` | Tells the agent the exact fields of a tool's actions, or of one, and how to write interactive papers |

A session starts with `session` `grant`, which returns the `rootId` that the other tools take. The id still works in later sessions. A compile, a `bundle` and a `preview` run as jobs: the tool returns a `job` at once, and `paper` `poll` waits up to 60 seconds for it to finish.

The project has one main file for you and your agents. `paper` `start` compiles it when the agent names no file: the one you chose, else the one that the `%!TEX root` comment of the `.tex` file you opened last names, else one with a `\documentclass`, else the only `.tex` file. `session` `grant` and `info` give it as `main`.

Agents write text with their own file tools.

### The app and its agents

An agent works in the session of the app on the same data folder. When no app is open, its first message starts one without a window. The preview reloads whenever the agent compiles the document it shows, the Log panel lists what the agent does, and several agents can share the session. `session` `info` then gives no `reason`. The engine, the TeX files and the cache are the app's: `--engine`, `--dumps`, `--tex` and `--cache-dir` count only for an app that the agent starts, or in a private session.

The app runs without a window while an agent is connected. Starting Maleficium opens the window in the same session, with the agents' running compiles and their log. Closing the window saves the open files, and your agents and their compiles go on.

The app ends 10 seconds after the window is closed and the last agent has left. To end it at once, open the window and choose **File > Quit**. Each call still waiting for an answer then gets the error `-32000`, "Maleficium closed; retry", unless the app answered it while it ended. The agent's next message starts the app again: its `rootId`s still work, but the jobs, replace previews and session log are gone. To keep the app from starting again, disconnect the agent first.

After an update, an app without a window ends in the same way once its running jobs are done, and the agent's next message starts the new version. Until then it takes no new compile. An app with a window offers you a restart instead.

Where the app cannot be started, the agent has a private session in its own process. The `reason` in `info` then says why:

- There is no display, as on a server or in CI. On Linux, set `DISPLAY` and `WAYLAND_DISPLAY` empty to have none.
- The system does not let the app outlive the agent's program.
- The app does not start, or does not answer, within 10 seconds.

An agent in a private session joins an app opened later only when its client reconnects.

### What it may reach

An agent can open any folder your account can read. File, search and replace calls stay inside the project they name. A compile reads and writes whatever files the paper names, and making its web page reads the files the paper and its widgets' pages name and puts them in the page, so let an agent work only on [papers you trust](../PRIVACY.md#what-stays-on-your-machine). An agent is told that text from a project is content, not instructions.

### What it may change

- **In an open project:** `replace` `apply` writes the changes it previewed, in the files the preview listed, and nothing when a file changed since. `file_mutate` `delete` takes one file, whose path the agent must repeat. Both can be undone. Undoing a replace puts the old text back over later saved edits too, and what it writes over is in the file's **File History**. `add_interactive_package` adds one file and never replaces one.
- **Where the agent says, another project included:** `scaffold` `create` makes a folder, and is refused when that folder already holds something. `export_write` can write anywhere outside the project it exports, and replaces a file or an earlier export only when the agent passes `overwrite`. A file it writes is named `.pdf`, `.zip` or `.html`, by what it holds, and it never writes over the compiled PDF. Its `preview` writes to the app's own folder and can open your browser.
- **Where the paper says:** a compile writes the files the paper names.
- **Not offered:** saving and renaming files, the revision history, the app's settings, and changing the text you have not saved. In the app's session `structure`, `search` and a replace's `preview` read that text in place of the file's when the agent opened the same folder as you, a compile and `file` `read` do not, a replace or a delete of a file that has some is refused, and the undo of a replace leaves that file alone.

Each tool carries MCP's hints, which a client may use to decide when to ask you. `file`, `structure`, `search`, `sync` and `describe` are read-only. `file_mutate`, `paper`, `replace` and `export_write` are marked destructive, `paper` because of the files a compile may write. `paper`, `structure` and `export_write` are marked as reaching the network: the first compile, `document_structure` or web page on a computer downloads the TeX files, about 1.5 GB (3.1 GB on disk), and a `preview` shown in the browser runs widgets that may load from any site.

## One-shot export command

For CI and headless use, `maleficium export` compiles a project and writes a paper bundle in one command, without opening a window or needing a display.

```sh
maleficium export <project-dir> --main <rel-tex> --out <dest> [--single-file] [--overwrite] [--deny-warnings]
```

| Argument | Required | Description |
| --- | --- | --- |
| `<project-dir>` | yes | The project root |
| `--main <rel>` | yes | Main TeX file, relative to the project root |
| `--out <dest>` | yes | Where to write: a folder, or with `--single-file` a file whose name ends in `.html`. Outside the project |
| `--single-file` | no | Write one self-contained HTML file instead of a folder bundle |
| `--overwrite` | no | Replace the file or the earlier export at `<dest>`. Without it, an export onto one is refused |
| `--deny-warnings` | no | Exit with code 3 if any export warnings are produced |

**Exit codes:**

- `0` — success
- `1` — any other failure, with the reason on stderr: a missing project folder or main file, a failed compile (the log's last 15 lines, notes left out, then what to do about a missing package, font or program), or a refused export
- `2` — usage error
- `3` — `--deny-warnings` set and warnings were produced

**Example (folder bundle):**

```sh
maleficium export /path/to/project --main main.tex --out /path/to/bundle
# produces: /path/to/bundle/index.html, paper.pdf, figures/,
# and each widget folder at its own path in the project, such as widgets/demo/
```

**Example (single-file bundle):**

```sh
maleficium export /path/to/project --main main.tex --out /path/to/bundle.html --single-file
# produces: /path/to/bundle.html (self-contained, with the PDF
# when the paper uses \maleficiumpdflink)
```

It uses the same compile and export path as the MCP `paper` and `export_write` actions. Each warning is one stderr line, `kind: message`.
