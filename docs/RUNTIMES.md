# Custom widget runtimes

A custom runtime is a small self-contained page that draws one interactive widget inside an exported paper bundle. The author writes `\interactiveruntime[runtime=stl-viewer@1, ...]{models/part.stl}`: the main argument is the file for the runtime's primary role, and `sources={<role>=<file>, ...}` names files for its other roles. A runtime with no sources takes an empty main argument, `{}`. The PDF shows the widget's poster; the web bundle mounts the runtime live next to it.

Working samples live in `embed-runtime/samples/`. Read them alongside this guide.

## Folder layout

Export reads the project copy at `runtimes/<name>@<major>/`. A draft can sit in any folder until it is installed there (see [Authoring flow](#authoring-flow-write-validate-install-approve-export)).

```
runtimes/caption-overlay@1/
  runtime.json        required
  index.html          required entry; classic scripts and styles only
  app.js, style.css   your own code, referenced from index.html
  vendor/<lib>/...    third-party code plus its licence file
  samples/<file>      at least one file per required source role
  README.md, LICENSE  optional
```

The package holds regular files only, no symlinks. File-count and size limits are `MAX_FILES` and `MAX_BYTES` in `src-tauri/core/src/widget_approval.rs`.

Metadata is carried for review but never exported into the page: `runtime.json`, `samples/`, `README.md`, `LICENSE`, and each vendored `licenseFile`. Everything else is inlined into one document, `widgets/<id>/index.html`. That document runs in a `sandbox="allow-scripts"` frame with no `eval`, no storage, no workers, no module `import`, and no network beyond the origins the runtime declares (`origins`, below).

## HTML folders

`\interactive[...]{widgets/demo/}` runs a folder of the project as a custom runtime with no manifest: the anonymous runtime `html:<folder>`, its path from the project root (`html:widgets/demo`). Its entry is `index.html`. It takes no sources, options, params, kit or licence, and plays no videos. Its origins are the folder's `widget.json` `csp` joined with the macro's `framedomains=` and `resourcedomains=` across the widgets that use it. It is approved, revoked, reviewed and exported as a package is, by that ref, without the scan; it need not answer the bridge, and is shown once its frame has loaded.

## runtime.json

The manifest names the runtime, its licence, the source files it accepts, its options, and its capabilities. Unknown fields are refused. The parser and every limit (patterns, lengths, counts, the licence allowlist in `LICENSES`, reserved names and option keys) are in `src-tauri/core/src/runtimes.rs` (`parse_manifest`). The fields:

- `contract`: `1`, or `3` for the composable fields below.
- `name`: matches the folder before `@`. `version`: `MAJOR.MINOR.PATCH`, with the major matching the folder.
- `title`, `description`, `authors`, `license` (from the allowlist).
- `sources`: the roles the widget binds files to. Each role is `{required, extensions, primary?, maxBytes?, description?}`. Exactly one role is `primary: true`, and it must be required: the macro's main argument fills it. Under contract 3, `sources` may be `{}` (see [A runtime with no sources](#a-runtime-with-no-sources)).
- `options`: an optional closed schema of string, number, integer and boolean properties, each with a default. The host sends them typed and defaulted. Any key may be an option except the macro's own arguments (`runtime`, `poster`, `height`, `width`, `id`, `alt`, `sources`, `plate`, `inline`, `primary`). Four keys mean the same for every runtime, and the package checks their shape at compile time: `camera` (a string: 16 numbers, or `pos=x,y,z target=x,y,z up=x,y,z`, sent with spaces), `size` (a string, `WxH`, which also shapes the PDF placeholder), `background` (a string, a hex colour or `transparent`) and `scale` (a number above 0, at most 8).
- `capabilities`: `{webgl, wasm?, players?}`. `wasm` defaults to false; see [WebAssembly](#webassembly). `players` lists the video providers (`youtube`, `vimeo`) the runtime may ask the page to play; see [VIDEO-EMBEDS.md](VIDEO-EMBEDS.md#players-in-your-own-runtime).
- `vendored`: each third-party library's name, version, allowlist licence (OFL-1.1 covers web fonts), `source` (a claim, never fetched), its `files` under `vendor/`, and its `licenseFile`.
- `origins`: optional, `{frameDomains, resourceDomains, connectDomains}`, the `https` origins the runtime's frame may embed, load images, scripts, styles, fonts and media from, and fetch from; the same shape and checks as an html folder's `widget.json` `csp`. They go into its widgets' policy only and are part of what the user approves: a runtime that declares an origin its approval did not cover always asks the user again, even with auto-approval on.

Contract 3 adds four fields, and lets `sources` be empty:

- `kit`: `{"version": "m-kit@1", "modules": [...]}`, the shared widget kit the runtime runs on. One pin covers every module. Modules are listed once each, from `KIT_MODULES`, one per file under `embed-runtime/src/kit/` (documented in `docs/KIT.md`).
- `params`: up to 16 values the widget owns and draws its own controls for, each `{type, default, description?, enum?, minimum?, maximum?, step?, maxLength?}` with the same rules as an option. `step` is above 0, for number and integer params. A param may not share a name with an option or the macro's arguments. A param is private, and the runtime starts it at its `default`, unless the author exports it (see "Document params").
- `selections`: up to 8 selections the widget reads and sets, each `{kind, description?}`: `kind` is `keys` (a set of data keys, such as picked points) or `interval` (one numeric range, such as a brush). A selection may not share a name with an option, a param or the macro's arguments. It does nothing unless the author binds it (see "Document selections").
- `extends`: the built-in this package layers on, such as `chart@1` (see [Extending a built-in](#extending-a-built-in)).

The built-in runtimes' manifests (`embed-runtime/src/<name>/runtime.json`) are contract 2, which only built-ins may use yet: roles may `repeat` or take a `remote` URL, options may name a `format` or be `pdf`-only, and `poster` is `render`, `crop` or `author`. A built-in may declare contract 3 to add `kit`, `params` and `selections`, keeping contract 2's fields; it extends nothing. Every built-in does: `chart@1` (on `chart` and `tooltip`), `table@1` (`table`), `model@1` (`scene3d`), `plotly@1` (`plotly` and `layout`), `video@1` and `youtube@1` (`layout`) are thin shells over kit modules, and the worked examples of a runtime built on the kit ([KIT.md](KIT.md)).

## Bridge messages

The only channel between the widget and its host is `postMessage`. Every message carries `mfw: 1`. Ignore anything not from `window.parent`.

Host to runtime:

- `init {protocol, widgetId, runtime, alt, options, sources, theme, params?, selections?}`. Each source arrives as bytes (`ArrayBuffer`) under its role name. `protocol` is the highest one both sides speak (see `ready`); `params` and `selections` come with protocol 2.
- `theme {mode, tokens}` when the colour mode changes.
- `snapshot-request {requestId}`. Never sent before `init`.
- Protocol 2: `param {name, value}` when a document param this widget binds changes. Never sent before `init`, and never to the widget whose change it was.
- Protocol 2: `selection {name, value}` when another widget sets a document selection this widget binds. Never sent before `init`, and never to the widget that set it.
- `player {state: open|closed|refused}`, the answer to a `player-open` or `player-close`.

Runtime to host:

- `ready {protocols?}`, once. `protocols` lists the protocols the runtime speaks, `[1, 2]`; a runtime that lists none gets protocol 1.
- `status {state: loading|loaded|error, message?}`, message at most 200 characters.
- `snapshot {requestId, png}`, a PNG data URL under 8 MiB.
- Protocol 2: `param-set {name, value}` sets a document param the widget owns.
- Protocol 2: `select {name, value}` sets a document selection the widget binds; `null` clears it.
- `player-open {provider, video, rect}` asks the page to frame a provider's player over the widget, `rect` being `[left, top, width, height]` in the widget's CSS pixels; `player-move {rect}` places it again and `player-close` removes it. The provider must be in `capabilities.players` ([VIDEO-EMBEDS.md](VIDEO-EMBEDS.md#players-in-your-own-runtime)).

### Document params (protocol 2)

A document param has one owner: the paper, or one widget. The bundle manifest's `params` gives each param's type, rules, default and owner, and each widget's `params` maps its local names to the document's. In protocol 2, `init` carries every param the widget binds under its local name: `{value, writable, type, minimum?, maximum?, step?, enum?}`, where `writable` is true only for the owner. The reader holds the values. It relays an owner's `param-set` to every other widget that binds the param, and a widget that starts later gets the current value in its `init`. A `param-set` from a widget that does not own the param, for a name it does not bind, or with a value outside the param's rules is dropped, and the reader logs a warning. Values are strings of up to 200 characters, finite numbers or booleans.

A paper's own params are declared in its TeX ([INTERACTIVE-PAPERS.md](INTERACTIVE-PAPERS.md), "Document params"): numbers, owned by `paper`, so no widget may write them. The author binds one to a widget with `bind={<local>=<name>}`, and the runtime decides what its local name means.

When `<local>` is one of the runtime's own `params`, the same key exports it instead: the widget owns document param `<name>`, with the type, rules and default its `runtime.json` gives, and its `init` marks it `writable`. Any other widget may follow it with `bind={<local>=<name>}` under a local name that is not one of its own params. A widget may also take over a param the paper declares, so the text and live equations show it: its runtime's param must be a number or integer whose range holds the paper's, the paper's default, range and decimals apply, and the text may not place a `\paramcontrol` for it. The exporter settles owners once every runtime is read, and refuses the export with the widgets named when two widgets export one name, a takeover does not fit, or a bind names a param nobody owns. The compile's diagnostics run the same check over the runtimes the project installs, so the editor shows it first. A widget left to its poster exports nothing: its followers keep their defaults, and the export warns. `embed-runtime/samples/series@1` is the worked example: its cursor `at` drawn with kit controls, set with `param-set` when exported.

### Document selections (protocol 2)

A selection is what a reader picked in one widget, for the others to show: the points they clicked (`keys`) or the range they brushed (`interval`). The author shares one with the same key as a param, `bind={<local>=<name>}`, where `<local>` is one of the runtime's `selections`. Every widget that binds `<name>` this way shares it, and none owns it: any of them may set it with `select`, and the reader relays the value to every other binder under its own local name. A widget that starts later gets the current value in its `init`, as `{kind, value}` under each local name; nothing is selected at first (`null`).

A `keys` value is an array of up to 1000 strings (each at most 200 characters) or finite numbers; an `interval` value is `[low, high]`, two finite numbers with `low <= high`; `null` clears either. A `select` for a name the widget does not bind, or a value not of the selection's kind, is dropped, and the reader logs a warning. What a key means is up to the widgets: give the data the widgets share one key field, and let each runtime map it to its own rows or marks. A selection has no form in the PDF, which prints every widget's poster unselected.

The exporter settles selections with the params, and refuses the export with the widgets named when two widgets declare one selection name of different kinds, a name is both a param and a selection, or a widget binds a selection under a local name its runtime does not declare as one. The compile's diagnostics say the same first. `series@1` declares the interval `span`, drawn with the kit's `controls.brush`; `chart@1` declares `select` (keys) and `brush` (an interval) and maps them to the spec's own params of those names ([INTERACTIVE-PAPERS.md](INTERACTIVE-PAPERS.md), "Linked selections").

Any other type is dropped. Do not send `size`: the exporter adds a reporter to every widget document that posts its height whenever it changes.

The reference implementation is `embed-runtime/src/bridge.ts`. Authors cannot import it; copy its built form, `embed-runtime/built/bridge/bridge.js`, into the package and load it with a classic `<script src="bridge.js">`.

## A runtime with no sources

A runtime that only follows params, such as a readout of a value another widget owns, declares `"sources": {}` under contract 3 and needs no `samples/`. Its widget takes an empty main argument and its `init` carries no sources:

```latex
\interactiveruntime[runtime=lag-readout@1, alt={...}, bind={window=window}]{}
```

A file in the main argument or `sources=` of such a widget is an error. The playground paper's `lag-readout@1` (`e2e/fixtures/playground/runtimes/`) is the worked example. To start one from caption-overlay, set `"contract": 3` and `"sources": {}`, delete `samples/`, and draw from `init`'s `params` instead of its sources.

## Layout: width from the host, height from your content

The reader gives a widget its column's width (or the author's `width=` fraction of it, at least 20rem when the column allows). The frame then follows your content's height, held between 120 px and the larger of 960 px and twice the window; past that it scrolls. Until the first height report the frame keeps the poster's shape. In a poster render the frame is the poster box: fill it as you would at that width.

- **Size from width, never from height.** No `height: 100%`, `100vh` or `innerHeight`: the frame follows the document, so a height taken from the frame grows until the cap. Give media `width: 100%` and an `aspect-ratio`, with a px `max-height` if needed.
- **Mobile first, one breakpoint.** The frame's viewport is your width, so `@media (min-width: 560px)` works. Below it, one column: controls, media, readout. Above it, side by side.
- **Controls wrap, never clip.** Use `flex-wrap` on button groups and shorten long labels below the breakpoint.
- **Touch targets of 44 px** under `@media (pointer: coarse)`, sliders included.
- **Nothing only on hover.** What a tooltip shows also appears in a readout, and a pointer pick also works from the keyboard.
- **Don't trap the page's scroll.** Plots take `touch-action: pan-y`. A stage that needs every gesture (a 3D orbit) takes `touch-action: none` and stays at most 480 px tall.
- **Keep your height steady.** If a control changes how much text shows, reserve the tallest state's height.
- **Redraw on width changes only.** `resize` also fires when your own height changes the frame; compare the width first.

## Tokens a runtime may rely on

`theme.tokens` holds the CSS custom properties listed in `theme::TOKENS` (`src-tauri/core/src/theme.rs`): fonts, sizes, spacing, UI colours, and the figure tokens. They are the paper's values with the author's reader stylesheet on top, so a widget drawn with them matches the page. Apply them on `:root`, as `applyTheme` in `bridge.ts` does.

Draw with the figure tokens:

- **Plate:** `--m-figure-bg` (backdrop), `--m-figure-surface`, `--m-figure-ink`, `--m-figure-accent`.
- **Palettes:** categorical `--m-cat-*`, sequential `--m-seq-*`, diverging `--m-div-{low,mid,high}`.

The plate is the widget's default backdrop. It is the page colour in the PDF poster, the reader's colour in the live page, or the author's `plate=` on that widget, which comes with an ink that reads on it. A runtime may offer its own background option; the plate is what it gets otherwise.

Fonts do not cross origins: the frame gets the font token's family names, not the font files.

## Scan rules

Before a package can be approved, `runtimes::scan::scan` (`src-tauri/core/src/runtimes/scan.rs`) checks its code statically. The sandbox's content security policy is the real boundary; the scan catches honest mistakes early. Each rule's id, message and hint are in that file.

Errors make the package invalid: it exports as its poster and cannot be approved. They cover:

- loading anything remote (absolute or `//` URLs in markup, CSS or quoted JS strings) or a `<meta>` refresh;
- dynamic code (`eval`, `new Function`, string timers) and module `import`/`export`;
- network, worker and storage APIs;
- WebAssembly without `capabilities.wasm`;
- a reference to a file not in the package.

Warnings let export proceed and are shown at approval: remote URLs inside vendored files, inlined files nothing references, `window.__` globals, and a package over the size budget.

Vendored files are checked only for remote URLs. Metadata is not scanned. The checks are regexes over `.html`, `.css` and `.js`, inline blocks included, so a match inside a comment is flagged and a split string slips through. In HTML, the attribute checks (`src`, `href`, `srcset`, `poster`, `data`, `action`) read only the markup: inline `<script>` and `<style>` bodies get the JS and CSS checks instead, so `var src = x;` is not a file reference. XML namespace names (`http://www.w3.org/2000/svg`, `/1999/xlink`, `/1999/xhtml`, `/XML/1998/namespace`, `/2000/xmlns/`, `/1998/Math/MathML`) are exempt from the remote-load check, since `createElementNS` loads nothing.

## Worked example: caption-overlay@1

`embed-runtime/samples/caption-overlay@1/` draws an image with a caption bar. It shows a manifest with one required source role and two options, an `index.html` that answers `init`, `theme` and `snapshot-request`, and a sample file. Copy it to start a plain draft. To try it, copy the folder to `runtimes/caption-overlay@1/` in a project and write:

```latex
\interactiveruntime[runtime=caption-overlay@1, poster=figures/photo.png,
  alt={Harbour at dusk}, id=fig-harbour, caption={Harbour at dusk}]{img/harbour.svg}
```

The main argument fills the primary role, `image`, so `sources=` does not name it again.

`bad-cdn@1` beside it is the negative example: one CDN `<script src>`, which fails the scan with `url-load`.

## WebAssembly

WebAssembly is opt-in. A runtime that compiles a module declares `"wasm": true` under `capabilities`. Undeclared use (the `WebAssembly` identifier, or a `.wasm` string or file reference) is a scan error. Vendored files are not checked for it; the policy catches what the scan misses.

Only a declaring runtime's document adds `'wasm-unsafe-eval'` to `script-src`. Every other directive is unchanged, and runtimes that do not declare never get it. Approving a runtime vouches for its WebAssembly as for the rest of its code. The bundle manifest records the declaration under the runtime's `capabilities`.

Without the token, browsers refuse to compile the module and the widget reports `status: error`. `embed-runtime/samples/wasm-sum@1/` is a declaring example: it sums a CSV with an embedded module.

## Proposed posters

An explicit `poster=` always wins. Without one, an approved runtime may propose its poster. During compile the app folds the runtime as an export would and renders it twice, once per colour mode, by sending `snapshot-request`. Both snapshots must be non-blank PNGs that differ (proof the runtime answers the theme); the light one becomes the poster. If the runtime is not approved, either snapshot fails, the pair matches, or it does not answer within the time limit, nothing is written and the PDF shows a placeholder.

Proposed posters are cached by the runtime's digest, its bound sources and options, and the theme. Any change to these renders a new poster on the next compile. If an export finds a poster made for an older runtime digest, it uses the placeholder and warns with `runtime-digest-changed`.

## Extending a built-in

A built-in is a package like any other: `embed-runtime/built/<name>/` holds its `index.html`, one readable classic script per part, and a sample per required role. A package with `"extends": "<builtin>"` runs as that package with its own files on top: a file at the same path replaces the built-in's, a new path adds one. Its manifest is the built-in's with its own top-level fields on top: each field it gives replaces the built-in's whole, except `vendored`, whose entries add to the built-in's. It always gives its own `contract` (3), `name`, `version`, `title`, `description`, `authors` and `license`. Fields it inherits keep the meaning the built-in gives them (repeated roles, option formats, the poster strategy); fields it gives itself are checked as a package's. `table@1` and `video@1` cannot be extended: their PDF side runs hooks by runtime name.

The parts are the extension points. Each runs in order and they share only globals:

- `chart@1`: `tooltip.js` defines `chartTooltip` (`handler`, given to Vega's `view.tooltip`, and `hide`); `main.js` draws the chart.
- `model@1`: `viewer.js`, the whole viewer.
- `plotly@1`: `main.js`, the whole runtime.

`embed-runtime/samples/chart-tip@1/` is the worked example: chart@1 with only its `tooltip.js` replaced. The scan, approval and export cover the layered result, so an app update that changes the built-in asks for approval again.

## Authoring flow: write, validate, install, approve, export

An agent drafts and installs the package through the app's MCP tools. Approval is the user's alone.

1. **Write.** Start a draft in any folder: copy caption-overlay for a plain package, or write a `runtime.json` with `"extends": "chart@1"` (or `model@1`, `plotly@1`) and a `LICENSE`, which validates untouched since every part, sample and field is the built-in's until you replace one ([Extending a built-in](#extending-a-built-in)). A package on the kit gives contract 3 and pins `m-kit@1` with the [kit modules](KIT.md) it uses. `describe` with `cluster: runtime_read` returns this document, the kit's API and the sources of the worked examples series@1 and chart-tip@1, and with `cluster: widget` the paper side ([INTERACTIVE-PAPERS.md](INTERACTIVE-PAPERS.md)), so an agent with only the MCP tools has the whole reference.
2. **Validate.** `runtime_read` with the `validate` action reports the manifest and scan findings for the folder given as `from` (an absolute path), or for a project's installed copy when given `root_id`. It changes nothing.
3. **Install.** `runtime_install` copies a folder that validates, `from`, into a project as `runtimes/<ref>/`; copying the folder by hand works too. A different copy already there is kept unless `replace` is true. Installing is not approving: when the runtime is not approved, the result sets `ask_user`, and the agent asks the user to approve it in View > Widgets. A first install always needs this.
4. **Approve.** The user approves the exact package content in View > Widgets, and can revoke it, or forget the decision so it asks again, there later. Auto-approval covers only an update to an approved runtime with the same licence and vendored libraries. Approval controls what runs inside the app: the in-app article and poster proposals.
5. **Export.** An export ships the runtime live whether or not it is approved, under the reader's sandbox and the widget's policy. Only a revoked, invalid or missing runtime exports as its poster, with a warning.
