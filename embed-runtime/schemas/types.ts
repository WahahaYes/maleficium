// Generated from src-tauri/core (maleficium-core). Do not edit: change the Rust types, then run MALEFICIUM_WRITE_TS=1 cargo test

export type AssetRecord = { "mode": "bundled", path: string, sha256: string, bytes: number, mime: string, source?: string | null, } | { "mode": "inline", sha256: string, bytes: number, mime: string, source?: string | null, } | { "mode": "remote", url: string, sha256: string, bytes: number, mime: string, source?: string | null, };

export type Author = { name: string, affiliations?: Array<string>, };

export type BoundParam = { value: string | number | boolean, 
/**
 * Whether this widget owns the param and may set it.
 */
writable: boolean, type: OptionType, minimum?: number | null, maximum?: number | null, step?: number | null, enum?: Array<string> | null, };

export type BoundSelection = { kind: SelectionKind, value: (string | number)[] | null, };

export type BridgeInit = { type: InitType, protocol: 1 | 2, widgetId: string, runtime: string, alt: string, 
/**
 * The runtime's options, typed and defaulted.
 */
options: Record<string, unknown>, theme: InitTheme, 
/**
 * Each source by role.
 */
sources: { [key in string]: SourceMeta }, 
/**
 * Protocol 2: the document params the widget binds, by local name.
 */
params?: { [key in string]: BoundParam } | null, 
/**
 * Protocol 2: the document selections the widget binds, by local name.
 */
selections?: { [key in string]: BoundSelection } | null, };

export type BundleManifest = { format: Format, formatVersion: 2, generator: Generator, source: Source, profile: BundleProfile, paper: Paper, pdf: Pdf, theme: ThemeRecord, 
/**
 * In document order: page, then top to bottom.
 */
widgets: Array<WidgetRecord>, 
/**
 * Live equations in document order.
 */
equations?: Array<EquationRecord>, 
/**
 * Document params by name (bridge protocol 2): each one's rules,
 * default and one owner.
 */
params?: { [key in string]: ParamRecord }, 
/**
 * Document selections by name (bridge protocol 2): what each holds;
 * every widget that binds one may set it.
 */
selections?: { [key in string]: SelectionRecord }, 
/**
 * The video players the reader frames when a widget asks; the page's
 * `frame-src` names them.
 */
players?: Array<Player>, 
/**
 * Every runtime a live widget runs, by ref (`<name>@<major>`, or
 * `html:<folder>`), built-in or custom.
 */
runtimes?: { [key in string]: RuntimeRecord }, 
/**
 * The kit modules the widgets run, stored once each.
 */
kit?: KitRecord | null, 
/**
 * Every poster and source, by key.
 */
assets: { [key in string]: AssetRecord }, };

export type BundleProfile = "folder" | "single-file";

export type Capabilities = { 
/**
 * The video players the runtime may ask the reader to frame over it
 * (the bridge's `play`): a widget frame has no origin, so a player
 * can only be made by the reader page.
 */
players?: Array<Player>, };

export type ColorMode = "light" | "dark";

export type Contents = "left" | "margin" | "top" | "inline" | "off";

export type EquationMode = "inline" | "widget";

export type EquationParam = { name: string, default: number, min: number, max: number, step: number, places: number, 
/**
 * The document param of this name: the equation follows it and draws
 * no control for it.
 */
document?: boolean, };

export type EquationRecord = { id: string, label?: string | null, 
/**
 * The typeset number; absent for `liveequation*`.
 */
number?: string | null, mode: EquationMode, alt?: string | null, params: Array<EquationParam>, results: Array<EquationResult>, };

export type EquationResult = { n: number, places: number, formula: string, };

export type FallbackCause = "runtime-missing" | "runtime-invalid" | "unapproved" | "revoked";

export type Format = "maleficium-paper-bundle";

export type Generator = { name: GeneratorName, version: string, };

export type GeneratorName = "maleficium";

export type InitTheme = { mode: ColorMode, tokens: { [key in string]: string }, };

export type InitType = "init";

export type KitModuleRecord = { sha256: string, bytes: number, 
/**
 * The kit modules this one reads, spliced before it.
 */
deps: Array<string>, 
/**
 * `kit/<name>.js` in a folder bundle; absent in a single file, whose
 * page holds the script.
 */
path?: string | null, };

export type KitRecord = { 
/**
 * `m-kit@<major>`.
 */
version: string, modules: { [key in string]: KitModuleRecord }, };

export type Measure = "narrow" | "default" | "wide" | "full";

export type OptionType = "string" | "number" | "integer" | "boolean";

export type Paper = { title: string, authors: Array<Author>, abstract?: string | null, reader: ReaderRecord, };

export type ParamRecord = { type: OptionType, default: string | number | boolean, 
/**
 * `paper`, or the id of the widget that owns it.
 */
owner: string, description?: string | null, minimum?: number | null, maximum?: number | null, step?: number | null, enum?: Array<string> | null, 
/**
 * A string value is at most 200 characters, whatever this says.
 */
maxLength?: number | null, 
/**
 * Decimals the article shows, for a paper-owned number.
 */
places?: number | null, };

export type Pdf = { 
/**
 * `paper.pdf` beside a folder's page; null in a single file, which
 * carries the PDF only in `#pdf-link`, when `paper.reader.pdfLink` is
 * not off.
 */
path: string | null, sha256: string, bytes: number, pages: number, };

export type PdfLink = "off" | "top" | "end";

export type Player = "youtube" | "vimeo";

export type ReaderRecord = { contents: Contents, measure: Measure, pdfLink: PdfLink, };

export type RuntimeRecord = { name: string, version: string, 
/**
 * True for a runtime the app embeds, false for a project's package or
 * html folder.
 */
builtin: boolean, 
/**
 * A package's approval digest, or a built-in's host document hash.
 */
digest: string, 
/**
 * The licence the runtime names, free text.
 */
license?: string | null, capabilities: Capabilities, };

export type SelectionKind = "keys" | "interval";

export type SelectionRecord = { kind: SelectionKind, };

export type Source = { 
/**
 * `sha256:<hex>` over the project's source files (those a source zip
 * holds: no hidden names, poster cache or compile outputs), each as
 * `<path>\0<sha256 hex>\n` with `/` separators in path order, then
 * `profile\0<profile>\nmain\0<main_rel>\n`: a host compares it to tell
 * whether a frozen export still matches its source.
 */
digest: string, };

export type SourceMeta = { name: string, mime: string, sha256: string, };

export type ThemeRecord = { id: string, contractVersion: number, };

export type WidgetCsp = { connectDomains: Array<string>, resourceDomains: Array<string>, frameDomains: Array<string>, };

export type WidgetRecord = { id: string, 
/**
 * `custom`, or the name of the built-in runtime that runs it.
 */
type: string, 
/**
 * The runtime's ref, listed in `runtimes` when the widget is live.
 */
runtime: string, 
/**
 * Why a custom widget exports as its poster only; absent when live.
 */
fallback?: FallbackCause | null, 
/**
 * `widgets/<id>/index.html` in a live folder widget.
 */
entry?: string | null, 
/**
 * The kit modules spliced into its document at mount, dependencies
 * first.
 */
kit?: Array<string>, page: number, 
/**
 * `[x0, y0, x1, y1]` in PDF user units, origin bottom-left.
 */
rect: [number, number, number, number], 
/**
 * The LaTeX `\label` of the enclosing float.
 */
label?: string | null, 
/**
 * The float's number as the PDF renders it (`3`, `3b`).
 */
figure?: string | null, 
/**
 * The poster's asset key.
 */
poster: string, 
/**
 * The text alternative, empty when the author gave none.
 */
alt: string, 
/**
 * The runtime's inputs by role: asset keys.
 */
sources: { [key in string]: string }, 
/**
 * The runtime's options, typed and defaulted; absent when the widget
 * falls back.
 */
options?: Record<string, unknown>, 
/**
 * The document params it binds: local name to the document's.
 */
params?: { [key in string]: string }, 
/**
 * The document selections it binds: local name to the document's.
 */
selections?: { [key in string]: string }, 
/**
 * The origins a live custom widget's runtime declares.
 */
csp?: WidgetCsp | null, };
