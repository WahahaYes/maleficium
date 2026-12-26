// Generated from crates/mfw-service. Do not edit:
// change the Rust types, then run
//   MALEFICIUM_WRITE_TS=1 cargo test

import type { BufferEdit, FileMatch, GraphEdge, Lookup, ProjectMacro, Query, Ranked, ReplaceApplied, ReplacePreview, SearchResult } from './index';
import type { CompilePhase, Diagnostic, Finding, MissingDependency, OutlineEntry } from './structure';

/** How the refusal of an export that `overwrite` would let through ends. */
export const PASS_OVERWRITE = "pass overwrite: true to replace it";

export type Rel = string;

export type RootId = string;

export type Watch = { "state": "watching" } | { "state": "unavailable", reason: string, };

export type ProjectInfo = { rootId: RootId, path: string, main: MainResolution, watch: Watch, };

export type SessionProject = { 
/**
 * Their ids.
 */
clients: Array<number>, 
/**
 * The compiles asked for in it that run or wait, and the last that ended
 * of each main file.
 */
compiles: Array<JobInfo>, rootId: RootId, path: string, main: MainResolution, watch: Watch, };

export type ClientKind = "window" | "agent" | "cli";

export type ClientInfo = { id: number, kind: ClientKind, 
/**
 * What it calls itself.
 */
name: string, };

export type SessionInfo = { pid: number, 
/**
 * Why the session is private, one process's own that nothing else can
 * join. `None` in the app's.
 */
reason: string | null, version: string, dataDir: string, projects: Array<SessionProject>, clients: Array<ClientInfo>, 
/**
 * Maleficium or its engine was replaced since the session began.
 */
updated: boolean, 
/**
 * How many times a job had moved on, for the events to go by
 * ([`JobInfo`]).
 */
rev: number, 
/**
 * The TeX files are not on this computer: the next compile installs them.
 */
texInstall?: TexInstall, };

export type Exported = { 
/**
 * The file written.
 */
path: string, bytes: number, 
/**
 * Root-relative paths packed (zip only; empty for a pdf).
 */
files: Array<string>, 
/**
 * What to know about the file, in a sentence (pdf only): it is older
 * than the last compile.
 */
warning?: string, };

export type OutputStamp = { path: string, mtimeMs: number, bytes: number, };

export type OutputInfo = { 
/**
 * `None` when no compile has left a pdf.
 */
stamp: OutputStamp | null, 
/**
 * The pdf's absolute path, when there is one.
 */
pdfPath: string | null, diagnostics: Diagnostics, 
/**
 * How this session's last compile ended, from whichever project.
 */
last?: LastCompile, 
/**
 * The end of the engine log, when asked for and there is one.
 */
log?: string, };

export type LastCompile = { status: JobStatus, 
/**
 * Why it left no pdf; `None` on success.
 */
failure: CompileFailure | null, 
/**
 * The failure (or cancel) in a sentence; empty on success.
 */
message: string, };

export type FileEntry = { name: string, entryType: string, };

export type FileStat = { size: number, 
/**
 * When it was last written, in epoch milliseconds.
 */
mtimeMs: number, isFile: boolean, isDir: boolean, };

export type Trashed = { 
/**
 * What `FileUndoTrash` takes to restore it.
 */
token: string, };

export type FileRevisions = { revisions: Array<Revision>, retention: RetentionInfo, };

export type Revision = { rev: string, 
/**
 * Milliseconds since the Unix epoch.
 */
at: number, bytes: number, 
/**
 * The replace batch this revision was taken for.
 */
batch?: string, };

export type RetentionInfo = { maxRevisionsPerFile: number, maxHistoryBytesPerProject: number, minRevisionsKeptPerFile: number, snapshotMaxFileBytes: number, 
/**
 * Revisions currently held across the project.
 */
revisions: number, 
/**
 * Summed distinct blob bytes currently held.
 */
bytes: number, };

export type RevisionSkipReason = "not-text" | "too-large" | "unchanged" | "new-file" | "unavailable" | "index-unreadable";

export type RecordOutcome = { stored: boolean, rev?: string, deduped?: boolean, reason?: RevisionSkipReason, };

export type BatchFile = { rel: string, rev: string, };

export type ReplaceUndone = { 
/**
 * The files put back on disk.
 */
restored: Array<BatchFile>, 
/**
 * The prior text of the files the caller keeps open.
 */
edits: Array<BufferEdit>, 
/**
 * The files left as they are.
 */
skipped: Array<ReplaceSkipped>, };

export type ReplaceSkipped = { rel: string, reason: string, };

export type TemplateInfo = { id: string, name: string, description: string, category: string, 
/**
 * Root-relative main file.
 */
main: string, };

export type TemplateList = { templates: Array<TemplateInfo>, };

export type Created = { 
/**
 * Absolute path of the new project folder.
 */
root: string, 
/**
 * Root-relative main file.
 */
main: string, };

export type ForwardHit = { page: number | null, };

export type InverseHit = { relPath: string | null, line: number | null, };

export type MainResolution = { rel: string | null, source: MainSource, 
/**
 * Every file the scan found, when it found several.
 */
candidates: Array<string>, 
/**
 * How many times it changed since the project was opened: of two, the
 * higher is the newer.
 */
rev: number, };

export type MainSource = "config" | "magic" | "scan" | "single" | "none";

export type OutlineDoc = { source: string, revision: string, rel: string, entries: Array<OutlineEntry>, truncated: number, };

export type GraphFile = { rel: string, exists: boolean, };

export type FileGraph = { source: string, revision: string, main: string, files: Array<GraphFile>, edges: Array<GraphEdge>, truncated: number, };

export type LabelDef = { key: string, rel: string, line: number, 
/**
 * Another definition of the same key exists in the document.
 */
duplicate: boolean, };

export type KeyUse = { key: string, rel: string, line: number, resolved: boolean, };

export type LabelsRefs = { source: string, revision: string, main: string, labels: Array<LabelDef>, refs: Array<KeyUse>, truncated: number, };

export type BibFile = { 
/**
 * The resource as written (`.bib` added for `\bibliography`).
 */
target: string, rel?: string, exists: boolean, external: boolean, entries: number, };

export type Citations = { source: string, revision: string, main: string, bibFiles: Array<BibFile>, cites: Array<KeyUse>, truncated: number, };

export type Diagnostics = { source: string, revision: string, main: string, diagnostics: Array<Diagnostic>, truncated: number, 
/**
 * The dependency the last compile lacked, and why.
 */
missing: MissingDependency | null, 
/**
 * False when no compile has run yet for this main file: `diagnostics`
 * is empty, `truncated` is 0, `missing` is None and `revision` is empty.
 * Run `start` then `poll` before reading diagnostics.
 */
compiled: boolean, };

export type Section = { id: string, title: string, level: number, };

export type Theorem = { id: string, kind: string, title?: string, statement: string, };

export type Equation = { id: string, tex: string, display: string, number?: string, };

export type Citation = { key: string, cites: number, entry?: string, };

export type Figure = { id: string, caption: string, graphic?: string, };

export type WidgetRef = { index: number, 
/**
 * Its `id=` as the last compile recorded it: absent before a compile
 * and when the paper's widgets have changed since.
 */
id?: string, 
/**
 * Its folder, from the project root: absent when `id` is.
 */
folder?: string, };

export type DocumentStructure = { source: string, revision: string, main: string, sections: Array<Section>, theorems: Array<Theorem>, equations: Array<Equation>, citations: Array<Citation>, figures: Array<Figure>, widgets: Array<WidgetRef>, truncated: number, };

export type JobStarted = { 
/**
 * The job to poll: a new one, or the queued one it joined.
 */
job: string, 
/**
 * The main file the job compiles or exports (root-relative).
 */
mainRel: string, joined: boolean, 
/**
 * The prechecks' findings, which inform and never block. None does not
 * mean nothing is missing: packages are checked only once the TeX files
 * are installed, and a failed check reports nothing. An export has none.
 */
prechecks: Array<Finding>, 
/**
 * The TeX files are not on this computer: the job installs them first.
 */
texInstall?: TexInstall, 
/**
 * Files of the project whose unsaved text, in any client, differs from
 * the disk the job reads.
 */
unsaved: Array<string>, };

export type TexInstall = { downloadBytes: number, installedBytes: number, };

export type TexFiles = { step: TexStep, done: number, total: number, };

export type TexStep = "waiting" | "download" | "check" | "unpack";

export type TexRemoval = { 
/**
 * The folder that holds those of every version of Maleficium.
 */
folder: string, 
/**
 * The space they take on the disk.
 */
bytes: number, };

export type JobStatus = "success" | "failed" | "timed-out" | "cancelled";

export type Progress = { 
/**
 * `None` until the engine reports a phase.
 */
phase: CompilePhase | null, 
/**
 * What the phase is about (a rerun's reason, a tool or file name).
 */
detail?: string, 
/**
 * TeX passes so far.
 */
pass: number, 
/**
 * Where the install is, in the phase `tex-files`.
 */
texFiles?: TexFiles, };

export type CompileOutcome = { status: JobStatus, 
/**
 * Why there is no pdf; `None` on success.
 */
failure: CompileFailure | null, 
/**
 * The failure (or cancel) in a sentence; empty on success.
 */
message: string, 
/**
 * The dependency the run lacked, when that is why it failed.
 */
missing: MissingDependency | null, 
/**
 * The structure and widget diagnostics read after the compile: the first
 * 100, errors before warnings when there are more.
 */
diagnostics: Array<Diagnostic>, 
/**
 * How many diagnostics are left out.
 */
truncated: number, 
/**
 * The pdf's absolute path, on success.
 */
pdfPath: string | null, };

export type ExportOutcome = { status: JobStatus, 
/**
 * Why nothing was exported; empty on success.
 */
message: string, 
/**
 * What the export wrote, on success.
 */
exported: BundleExported | null, };

export type JobOutcome = { "kind": "compile" } & CompileOutcome | { "kind": "export" } & ExportOutcome;

export type JobRecord = { 
/**
 * Every line once finished; the last few while running.
 */
lines: Array<string>, progress: Progress, outcome: JobOutcome | null, };

export type SessionEvent = { "event": "projectClosed", root: RootId, } | { "event": "mainChanged", root: RootId, main: MainResolution, } | { "event": "filesChanged", root: RootId, changes: Array<WatchEvent>, origin: Origin, } | { "event": "outputChanged", root: RootId, main: string, stamp: OutputStamp | null, } | { "event": "updated", path: string, } | { "event": "job", root: RootId, rev: number, job: JobInfo, } | { "event": "jobLine", root: RootId, job: string, text: string, } | { "event": "log" } & LogEntry;

export type Origin = "external" | { "client": number };

export type JobKind = "compile" | "bundle" | "preview";

export type JobInfo = { id: string, kind: JobKind, 
/**
 * The main file it compiles or exports (root-relative).
 */
main: string, 
/**
 * Who asked for it.
 */
actor: Actor, 
/**
 * What the prechecks found as it was last asked for; an export has none.
 */
prechecks: Array<Finding>, progress: Progress, state: JobState, };

export type JobState = { "type": "waiting" } | { "type": "running", 
/**
 * When it began, after any install of the TeX files, in milliseconds
 * since 1970.
 */
sinceMs: number, } | { "type": "ended", outcome: JobOutcome, };

export type LogEntry = { 
/**
 * Its place in the session's log, from 1; 0 for a crash.
 */
seq: number, 
/**
 * Milliseconds since the Unix epoch.
 */
at: number, level: Level, 
/**
 * Whoever asked for it; the app for what nobody did.
 */
actor: Actor, 
/**
 * The project it is about.
 */
root?: RootId, kind: LogKind, 
/**
 * Why it failed.
 */
error?: string, 
/**
 * All of it in a sentence.
 */
message: string, };

export type Level = "info" | "warn" | "error";

export type LogKind = { "type": "session", what: SessionWhat, } | { "type": "compile", 
/**
 * None was made for a refused compile.
 */
job?: string, 
/**
 * Root-relative; none when a refused compile named none.
 */
main?: string, what: CompileWhat, } | { "type": "file", op: FileOp, 
/**
 * The files, root-relative: the first 50. The message counts them all.
 */
rels: Array<string>, } | { "type": "export", job?: string, 
/**
 * Root-relative; none for a zip.
 */
main?: string, what: ExportWhat, };

export type KindName = "session" | "compile" | "file" | "export";

export type SessionWhat = { "type": "started", version: string, pid: number, dataDir: string, } | { "type": "cannotStart", reason: string, } | { "type": "crashed", message: string, 
/**
 * The source file's name and the line.
 */
location: string, } | { "type": "projectOpened", path: string, } | { "type": "projectClosed" } | { "type": "mainSet", rel: string, } | { "type": "agentConnected", name: string, } | { "type": "agentLeft", name: string, } | { "type": "updated" } | { "type": "texInstalling" } | { "type": "texInstalled" } | { "type": "watchUnavailable", reason: string, } | { "type": "problem", message: string, } | { "type": "viewing", rel?: Rel, preview?: PreviewShown, };

export type PreviewShown = { "type": "ok", main: Rel, 
/**
 * Which writing of the pdf it is.
 */
stamp: string, } | { "type": "failed", main: Rel, error: string, };

export type CompileWhat = { "type": "started", 
/**
 * The first 50.
 */
prechecks: Array<Finding>, } | { "type": "finished", status: JobStatus, secs: number, 
/**
 * The first 50.
 */
problems: Array<Diagnostic>, 
/**
 * How many problems are left out.
 */
more: number, missing?: MissingDependency, } | { "type": "refused" };

export type FileOp = { "type": "saved" } | { "type": "created" } | { "type": "renamed", to: string, } | { "type": "trashed" } | { "type": "untrashed" } | { "type": "restored", rev: string, } | { "type": "replaced", 
/**
 * None was made when it failed.
 */
batch?: string, 
/**
 * How many matches.
 */
count: number, } | { "type": "replaceUndone", batch: string, } | { "type": "mkdir" } | { "type": "changedOnDisk" } | { "type": "conflict" };

export type ExportWhat = { "type": "pdf", dest: string, } | { "type": "zip", dest: string, } | { "type": "bundle", dest: string, profile: BundleProfile, 
/**
 * How many widgets and bytes it holds; none when nothing was exported.
 */
widgets?: number, bytes?: number, } | { "type": "preview" };

export type Actor = "user" | "agent" | "app";

export type CompileFailure = "spawn-failed" | "engine-error" | "tex-files" | "missing-dependency" | "cancelled";

export type BundleProfile = "folder" | "single-file";

export type BundleWarningKind = "earlier-compile" | "unfolded-files" | "fold-limit" | "metadata" | "conversion" | "widget-join" | "figure" | "reader-style" | "placeholder-poster" | "leftover-folder";

export type BundleWarning = { kind: BundleWarningKind, message: string, };

export type BundleExported = { 
/**
 * The folder written, or for single-file the file.
 */
path: string, profile: BundleProfile, 
/**
 * Total bytes written.
 */
bytes: number, widgets: number, warnings: Array<BundleWarning>, };

export type ArticleAnchor = { id: string, text: string, };

export type ArticleView = { html: string, anchors: Array<ArticleAnchor>, };

export type WatchChange = "create" | "modify" | "delete";

export type WatchEvent = { rel: string, change: WatchChange, };

export type ProjectOpenParams = { 
/**
 * The absolute path of the project folder.
 */
path: string, };

export type ProjectCloseParams = { rootId: RootId, };

export type SessionInfoParams = Record<symbol, never>;

export type MainSetParams = { rootId: RootId, rel: Rel, };

export type FileReadParams = { rootId: RootId, rel: Rel, };

export type FileReadBytesParams = { rootId: RootId, rel: Rel, };

export type FileListParams = { rootId: RootId, 
/**
 * The project's own folder when absent.
 */
rel: Rel, };

export type FileStatParams = { rootId: RootId, rel: Rel, };

export type FileSaveParams = { rootId: RootId, rel: Rel, text: string, 
/**
 * The text the caller last read: the save is refused when the disk
 * holds something else. Without it the save only creates a file.
 */
base: string | null, };

export type FileRenameParams = { rootId: RootId, oldRel: Rel, newRel: Rel, };

export type FileMkdirParams = { rootId: RootId, rel: Rel, };

export type FileTrashParams = { rootId: RootId, rel: Rel, 
/**
 * `rel` again: without it the call is refused.
 */
confirm: Rel | null, };

export type FileUndoTrashParams = { rootId: RootId, 
/**
 * What the delete returned.
 */
token: string, };

export type CompileStartParams = { rootId: RootId, 
/**
 * The project's main file when absent.
 */
mainRel: Rel | null, };

export type JobPollParams = { job: string, 
/**
 * How long to wait for the job to finish, in milliseconds: 0 when
 * absent, 60000 at most.
 */
waitMs: number | null, 
/**
 * How many of a running job's last lines to return, 50 when absent;
 * a finished job returns every line.
 */
tail: number | null, };

export type JobCancelParams = { job: string, };

export type OutputInfoParams = { rootId: RootId, mainRel: Rel, 
/**
 * How many of the engine log's last lines to return.
 */
logTail: number | null, };

export type OutputPdfBytesParams = { rootId: RootId, mainRel: Rel, };

export type OutputsCleanParams = { rootId: RootId, mainRel: Rel, };

export type SyncForwardParams = { rootId: RootId, mainRel: Rel, texRel: Rel, 
/**
 * 1-based.
 */
line: number, };

export type SyncInverseParams = { rootId: RootId, mainRel: Rel, 
/**
 * 1-based.
 */
page: number, 
/**
 * Points (1/72 inch) from the page's left edge.
 */
x: number, 
/**
 * Points from the page's top edge.
 */
y: number, };

export type OutlineParams = { rootId: RootId, rel: Rel, 
/**
 * The file's text as the caller holds it, read in place of the
 * indexed one.
 */
text: string | null, };

export type FileGraphParams = { rootId: RootId, mainRel: Rel, };

export type LabelsRefsParams = { rootId: RootId, mainRel: Rel, };

export type CitationsParams = { rootId: RootId, mainRel: Rel, };

export type DocumentStructureParams = { rootId: RootId, mainRel: Rel, };

export type DefinitionAtParams = { rootId: RootId, rel: Rel, 
/**
 * 1-based.
 */
line: number, 
/**
 * The 0-based UTF-16 column.
 */
col: number, 
/**
 * The file's text as the caller holds it, read in place of the
 * indexed one.
 */
text: string | null, 
/**
 * Inputs resolve from its folder, else from the root.
 */
mainRel: Rel | null, };

export type MacrosParams = { rootId: RootId, };

export type SearchTextParams = { rootId: RootId, query: Query, 
/**
 * Files of this document rank first.
 */
mainRel: Rel | null, 
/**
 * How many hits to return: 100 when absent, 1000 at most.
 */
max: number | null, };

export type SearchFilesParams = { rootId: RootId, 
/**
 * A fuzzy file name.
 */
name: string, 
/**
 * How many files to return: 50 when absent.
 */
max: number | null, };

export type FuzzyRankParams = { query: string, items: Array<string>, max: number | null, };

export type ReplacePreviewParams = { rootId: RootId, query: Query, 
/**
 * With a regular expression, `$1` or `${name}` is a group's text.
 */
replacement: string, 
/**
 * Files of this document rank first.
 */
mainRel: Rel | null, };

export type ReplaceApplyParams = { rootId: RootId, 
/**
 * What the preview returned.
 */
token: string, 
/**
 * Files open in the caller's buffers: their new text comes back
 * instead of being written.
 */
keepOpen: Array<Rel>, };

export type ReplaceUndoParams = { rootId: RootId, 
/**
 * What the apply returned.
 */
batch: string, 
/**
 * Files open in the caller's buffers: their prior text comes
 * back instead of being written.
 */
keepOpen: Array<Rel>, };

export type HistoryListParams = { rootId: RootId, rel: Rel, };

export type HistoryGetParams = { rootId: RootId, rel: Rel, rev: string, };

export type HistoryRestoreParams = { rootId: RootId, rel: Rel, rev: string, };

export type TemplateListParams = Record<symbol, never>;

export type TemplateCreateParams = { 
/**
 * A template's id.
 */
template: string, 
/**
 * The absolute folder the project goes in. Required, except for
 * `welcome`, which without one goes in the app's data folder.
 */
parent: string | null, 
/**
 * The project's folder name: the template's id when absent.
 */
name: string | null, };

export type PackageAddInteractiveParams = { rootId: RootId, mainRel: Rel, };

export type ExportPdfParams = { rootId: RootId, mainRel: Rel, 
/**
 * An absolute path outside the project, in a folder that exists.
 */
dest: string, 
/**
 * Replace what is at `dest`: without it the export is refused there.
 */
overwrite: boolean, };

export type ExportZipParams = { rootId: RootId, 
/**
 * An absolute path outside the project, in a folder that exists.
 */
dest: string, 
/**
 * Replace what is at `dest`: without it the export is refused there.
 */
overwrite: boolean, };

export type ExportBundleParams = { rootId: RootId, mainRel: Rel, 
/**
 * An absolute path outside the project, in a folder that exists.
 */
dest: string, profile: BundleProfile, 
/**
 * Replace what is at `dest`: without it the export is refused there.
 */
overwrite: boolean, };

export type ExportPreviewParams = { rootId: RootId, mainRel: Rel, 
/**
 * Open the page in the default browser once it is written.
 */
open: boolean, };

export type ArticleBuildParams = { rootId: RootId, mainRel: Rel, };

export type TexRemovableParams = Record<symbol, never>;

export type TexRemoveParams = Record<symbol, never>;

export type BufferSyncParams = { rootId: RootId, rel: Rel, 
/**
 * The caller's unsaved text of `rel`; without it, the caller holds none.
 */
text: string | null, };

export type LogTailParams = { 
/**
 * Only entries with a higher `seq`.
 */
since: number | null, kinds: Array<KindName> | null, 
/**
 * Leaves out the entries below it. A compile that succeeded with
 * warnings is `info`.
 */
minLevel: Level | null, 
/**
 * Only entries about this project.
 */
rootId: RootId | null, 
/**
 * How many entries to return, the newest: 100 when absent. The
 * session holds 1000.
 */
max: number | null, };

export type ViewReportParams = { 
/**
 * The file the window shows now.
 */
rel: Rel | null, 
/**
 * Whether the user opened it or switched to it. Without it, it shows
 * because another one closed.
 */
opened: boolean, 
/**
 * How its preview took a pdf.
 */
preview: PreviewShown | null, 
/**
 * The project of both. A report does not hold it open.
 */
rootId: RootId | null, };

export type Request = { "op": "projectOpen", "params": ProjectOpenParams } | { "op": "projectClose", "params": ProjectCloseParams } | { "op": "sessionInfo", "params": SessionInfoParams } | { "op": "mainSet", "params": MainSetParams } | { "op": "fileRead", "params": FileReadParams } | { "op": "fileList", "params": FileListParams } | { "op": "fileStat", "params": FileStatParams } | { "op": "fileSave", "params": FileSaveParams } | { "op": "fileRename", "params": FileRenameParams } | { "op": "fileMkdir", "params": FileMkdirParams } | { "op": "fileTrash", "params": FileTrashParams } | { "op": "fileUndoTrash", "params": FileUndoTrashParams } | { "op": "compileStart", "params": CompileStartParams } | { "op": "jobPoll", "params": JobPollParams } | { "op": "jobCancel", "params": JobCancelParams } | { "op": "outputInfo", "params": OutputInfoParams } | { "op": "outputsClean", "params": OutputsCleanParams } | { "op": "syncForward", "params": SyncForwardParams } | { "op": "syncInverse", "params": SyncInverseParams } | { "op": "outline", "params": OutlineParams } | { "op": "fileGraph", "params": FileGraphParams } | { "op": "labelsRefs", "params": LabelsRefsParams } | { "op": "citations", "params": CitationsParams } | { "op": "documentStructure", "params": DocumentStructureParams } | { "op": "definitionAt", "params": DefinitionAtParams } | { "op": "macros", "params": MacrosParams } | { "op": "searchText", "params": SearchTextParams } | { "op": "searchFiles", "params": SearchFilesParams } | { "op": "fuzzyRank", "params": FuzzyRankParams } | { "op": "replacePreview", "params": ReplacePreviewParams } | { "op": "replaceApply", "params": ReplaceApplyParams } | { "op": "replaceUndo", "params": ReplaceUndoParams } | { "op": "historyList", "params": HistoryListParams } | { "op": "templateList", "params": TemplateListParams } | { "op": "templateCreate", "params": TemplateCreateParams } | { "op": "packageAddInteractive", "params": PackageAddInteractiveParams } | { "op": "exportPdf", "params": ExportPdfParams } | { "op": "exportZip", "params": ExportZipParams } | { "op": "exportBundle", "params": ExportBundleParams } | { "op": "exportPreview", "params": ExportPreviewParams } | { "op": "articleBuild", "params": ArticleBuildParams } | { "op": "texRemovable", "params": TexRemovableParams } | { "op": "texRemove", "params": TexRemoveParams } | { "op": "bufferSync", "params": BufferSyncParams } | { "op": "logTail", "params": LogTailParams } | { "op": "viewReport", "params": ViewReportParams };

export type Response = { "op": "projectOpen", "result": ProjectInfo } | { "op": "projectClose", "result": null } | { "op": "sessionInfo", "result": SessionInfo } | { "op": "mainSet", "result": MainResolution } | { "op": "fileRead", "result": string } | { "op": "fileList", "result": Array<FileEntry> } | { "op": "fileStat", "result": FileStat | null } | { "op": "fileSave", "result": RecordOutcome } | { "op": "fileRename", "result": null } | { "op": "fileMkdir", "result": null } | { "op": "fileTrash", "result": Trashed } | { "op": "fileUndoTrash", "result": string } | { "op": "compileStart", "result": JobStarted } | { "op": "jobPoll", "result": JobRecord } | { "op": "jobCancel", "result": null } | { "op": "outputInfo", "result": OutputInfo } | { "op": "outputsClean", "result": number } | { "op": "syncForward", "result": ForwardHit } | { "op": "syncInverse", "result": InverseHit } | { "op": "outline", "result": OutlineDoc } | { "op": "fileGraph", "result": FileGraph } | { "op": "labelsRefs", "result": LabelsRefs } | { "op": "citations", "result": Citations } | { "op": "documentStructure", "result": DocumentStructure } | { "op": "definitionAt", "result": Lookup | null } | { "op": "macros", "result": Array<ProjectMacro> } | { "op": "searchText", "result": SearchResult } | { "op": "searchFiles", "result": Array<FileMatch> } | { "op": "fuzzyRank", "result": Array<Ranked> } | { "op": "replacePreview", "result": ReplacePreview } | { "op": "replaceApply", "result": ReplaceApplied } | { "op": "replaceUndo", "result": ReplaceUndone } | { "op": "historyList", "result": FileRevisions } | { "op": "templateList", "result": TemplateList } | { "op": "templateCreate", "result": Created } | { "op": "packageAddInteractive", "result": string } | { "op": "exportPdf", "result": Exported } | { "op": "exportZip", "result": Exported } | { "op": "exportBundle", "result": JobStarted } | { "op": "exportPreview", "result": JobStarted } | { "op": "articleBuild", "result": ArticleView } | { "op": "texRemovable", "result": TexRemoval } | { "op": "texRemove", "result": null } | { "op": "bufferSync", "result": null } | { "op": "logTail", "result": Array<LogEntry> } | { "op": "viewReport", "result": null };

export type BlobRequest = { "op": "fileReadBytes", "params": FileReadBytesParams } | { "op": "outputPdfBytes", "params": OutputPdfBytesParams } | { "op": "historyGet", "params": HistoryGetParams } | { "op": "historyRestore", "params": HistoryRestoreParams };

/** Params by operation name, derived from `Request`. */
export type OpParams = { [R in Request as R["op"]]: R["params"] };

/** Results by operation name, derived from `Response`. */
export type OpResult = { [R in Response as R["op"]]: R["result"] };

/** Params by blob name, derived from `BlobRequest`. */
export type BlobParams = { [R in BlobRequest as R["op"]]: R["params"] };
