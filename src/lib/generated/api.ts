// Generated from src-tauri/core (maleficium-core). Do not edit:
// change the Rust types, then run
//   MALEFICIUM_WRITE_TS=1 cargo test

import type { Actor, BatchFile, BundleProfile, BusEvent, CompileFailure, CompileLine, RecordOutcome, RetentionInfo, Revision, WatchChange } from './events';
import type { FileMatch, Lookup, ProjectMacro, Query, Ranked, ReplaceApplied, ReplacePreview, SearchResult } from './index';
import type { CompilePhase, Diagnostic, Finding, MissingDependency, Outline } from './structure';

export type ProjectGrant = { path: string, rootId: string, };

export type Exported = { 
/**
 * The file written.
 */
path: string, bytes: number, 
/**
 * Root-relative paths packed (zip only; empty for a pdf).
 */
files: Array<string>, };

export type OutputStamp = { path: string, mtimeMs: number, bytes: number, };

export type FileEntry = { name: string, entryType: string, };

export type FileStat = { size: number, isFile: boolean, isDir: boolean, };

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

export type MainResolution = { main: string | null, source: MainSource, candidates: Array<string>, };

export type MainSource = "config" | "magic" | "scan" | "single" | "none";

export type GrantProjectParams = { root: string, };

export type CompileStartParams = { rootId: string, mainRel: string, };

export type JobPollParams = { job: string, waitMs: number | null, tail: number | null, };

export type JobCancelParams = { job: string, };

export type JobStarted = { job: string, joined: boolean, prechecks: Array<Finding>, };

export type JobStatus = "running" | "success" | "failed" | "timed-out" | "cancelled";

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
 * Files downloaded so far.
 */
fetched: number, 
/**
 * Downloads that failed so far.
 */
fetchFailed: number, };

export type CompileOutcome = { 
/**
 * Never [`JobStatus::Running`].
 */
status: JobStatus, 
/**
 * Why there is no pdf; `None` on success.
 */
failure: CompileFailure | null, 
/**
 * The failure (or cancel) in a sentence; empty on success.
 */
message: string, 
/**
 * The dependency the run lacked, when that is why it failed (or the
 * bundle changed under a clean run).
 */
missing: MissingDependency | null, 
/**
 * The structure and widget diagnostics read after the compile.
 */
diagnostics: Array<Diagnostic>, 
/**
 * The pdf's absolute path, on success.
 */
pdfPath: string | null, };

export type ExportOutcome = { 
/**
 * Never [`JobStatus::Running`].
 */
status: JobStatus, 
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

export type SessionEvent = { "event": "job", job: string, kind: JobKind, root: string, main: string, actor: Actor, update: JobUpdate, };

export type JobKind = "compile" | "bundle" | "preview";

export type JobUpdate = { "type": "line" } & CompileLine | { "type": "done" } & JobOutcome;

export type OutputStampParams = { rootId: string, mainRel: string, };

export type OutputPdfBytesParams = { rootId: string, mainRel: string, };

export type ExportPdfParams = { rootId: string, mainRel: string, dest: string, };

export type ExportZipParams = { rootId: string, dest: string, };

export type OutputsFreshParams = { rootId: string, mainRel: string, };

export type CleanOutputsParams = { rootId: string, mainRel: string, };

export type TemplatesListParams = Record<symbol, never>;

export type TemplateInstantiateParams = { template: string, parent: string, name: string, };

export type TemplateWelcomeParams = Record<symbol, never>;

export type PackageAddInteractiveParams = { rootId: string, mainRel: string, };

export type ExportBundleParams = { rootId: string, mainRel: string, dest: string, profile: BundleProfile, };

export type ExportPreviewParams = { rootId: string, mainRel: string, open: boolean, };

export type ArticleBuildParams = { rootId: string, mainRel: string, };

export type BundleWarningKind = "unfolded-files" | "fold-limit" | "metadata" | "conversion" | "widget-join" | "figure" | "runtime" | "reader-style" | "placeholder-poster";

export type BundleWarning = { kind: BundleWarningKind, message: string, };

export type BundleExported = { 
/**
 * The folder written, or for single-file the file.
 */
path: string, profile: BundleProfile, 
/**
 * Total bytes written.
 */
bytes: number, widgets: number, assets: number, warnings: Array<BundleWarning>, };

export type ArticleAnchor = { id: string, text: string, };

export type ArticleServed = { token: string, anchors: Array<ArticleAnchor>, };

export type ForwardSyncParams = { rootId: string, mainRel: string, texRel: string, line: number, };

export type InverseSyncParams = { rootId: string, mainRel: string, page: number, x: number, y: number, };

export type StructureOutlineParams = { text: string, };

export type HistoryRecordParams = { rootId: string, rel: string, text: string, };

export type HistoryListParams = { rootId: string, rel: string, };

export type HistoryRetentionParams = { rootId: string, };

export type HistoryBatchFilesParams = { rootId: string, batch: string, };

export type HistoryGetParams = { rootId: string, rel: string, rev: string, };

export type HistoryRestoreParams = { rootId: string, rel: string, rev: string, };

export type IndexOpenParams = { rootId: string, };

export type IndexWatchedParams = { rootId: string, watched: boolean, };

export type IndexTouchParams = { rootId: string, paths: Array<string>, };

export type WatchStartParams = { rootId: string, };

export type WatchPollParams = { rootId: string, };

export type WatchStopParams = { rootId: string, };

export type WatchEvent = { rel: string, change: WatchChange, };

export type IndexOverlayParams = { rootId: string, rel: string, text: string | null, };

export type IndexSearchParams = { rootId: string, query: Query, mainRel: string | null, max: number | null, };

export type IndexFindFilesParams = { rootId: string, query: string, max: number | null, };

export type IndexReplacePreviewParams = { rootId: string, query: Query, replacement: string, mainRel: string | null, };

export type IndexReplaceApplyParams = { rootId: string, token: string, keepOpen: Array<string>, };

export type FuzzyRankParams = { query: string, items: Array<string>, max: number | null, };

export type IndexDefinitionAtParams = { rootId: string, line: string, col: number, mainRel: string | null, };

export type IndexMacrosParams = { rootId: string, };

export type MainResolveParams = { rootId: string, openedAbs: string | null, };

export type MainSetAssociationParams = { rootId: string, rel: string, };

export type FileReadParams = { rootId: string, rel: string, };

export type FileReadBytesParams = { rootId: string, rel: string, };

export type FileWriteParams = { rootId: string, rel: string, text: string, };

export type FileSaveParams = { rootId: string, rel: string, text: string, base: string | null, };

export type FileListParams = { rootId: string, rel: string, };

export type FileRenameParams = { rootId: string, oldRel: string, newRel: string, };

export type FileMkdirParams = { rootId: string, rel: string, };

export type FileRemoveParams = { rootId: string, rel: string, recursive: boolean, };

export type FileStatParams = { rootId: string, rel: string, };

export type FileTrashParams = { rootId: string, rel: string, confirm: string, };

export type FileUndoTrashParams = { rootId: string, trashPath: string, };

export type EventAppendParams = { events: Array<BusEvent>, };

export type EventRotateParams = Record<symbol, never>;

export type RotateReport = { path: string, kept: number, dropped: number, };

export type Request = { "op": "grantProjectAccess", "params": GrantProjectParams } | { "op": "compileStart", "params": CompileStartParams } | { "op": "jobPoll", "params": JobPollParams } | { "op": "jobCancel", "params": JobCancelParams } | { "op": "outputStamp", "params": OutputStampParams } | { "op": "exportPdf", "params": ExportPdfParams } | { "op": "exportZip", "params": ExportZipParams } | { "op": "outputsFresh", "params": OutputsFreshParams } | { "op": "cleanOutputs", "params": CleanOutputsParams } | { "op": "templatesList", "params": TemplatesListParams } | { "op": "templateInstantiate", "params": TemplateInstantiateParams } | { "op": "templateWelcome", "params": TemplateWelcomeParams } | { "op": "packageAddInteractive", "params": PackageAddInteractiveParams } | { "op": "exportBundle", "params": ExportBundleParams } | { "op": "exportPreview", "params": ExportPreviewParams } | { "op": "articleBuild", "params": ArticleBuildParams } | { "op": "forwardSync", "params": ForwardSyncParams } | { "op": "inverseSync", "params": InverseSyncParams } | { "op": "structureOutline", "params": StructureOutlineParams } | { "op": "historyRecord", "params": HistoryRecordParams } | { "op": "historyList", "params": HistoryListParams } | { "op": "historyRetention", "params": HistoryRetentionParams } | { "op": "historyBatchFiles", "params": HistoryBatchFilesParams } | { "op": "indexOpen", "params": IndexOpenParams } | { "op": "indexWatched", "params": IndexWatchedParams } | { "op": "indexTouch", "params": IndexTouchParams } | { "op": "watchStart", "params": WatchStartParams } | { "op": "watchPoll", "params": WatchPollParams } | { "op": "watchStop", "params": WatchStopParams } | { "op": "indexOverlay", "params": IndexOverlayParams } | { "op": "indexSearch", "params": IndexSearchParams } | { "op": "indexFindFiles", "params": IndexFindFilesParams } | { "op": "indexReplacePreview", "params": IndexReplacePreviewParams } | { "op": "indexReplaceApply", "params": IndexReplaceApplyParams } | { "op": "fuzzyRank", "params": FuzzyRankParams } | { "op": "indexDefinitionAt", "params": IndexDefinitionAtParams } | { "op": "indexMacros", "params": IndexMacrosParams } | { "op": "mainResolve", "params": MainResolveParams } | { "op": "mainSetAssociation", "params": MainSetAssociationParams } | { "op": "fileRead", "params": FileReadParams } | { "op": "fileReadBytes", "params": FileReadBytesParams } | { "op": "fileWrite", "params": FileWriteParams } | { "op": "fileSave", "params": FileSaveParams } | { "op": "fileList", "params": FileListParams } | { "op": "fileRename", "params": FileRenameParams } | { "op": "fileMkdir", "params": FileMkdirParams } | { "op": "fileRemove", "params": FileRemoveParams } | { "op": "fileStat", "params": FileStatParams } | { "op": "fileTrash", "params": FileTrashParams } | { "op": "fileUndoTrash", "params": FileUndoTrashParams } | { "op": "eventAppend", "params": EventAppendParams } | { "op": "eventRotate", "params": EventRotateParams };

export type Response = { "op": "grantProjectAccess", "result": ProjectGrant } | { "op": "compileStart", "result": JobStarted } | { "op": "jobPoll", "result": JobRecord } | { "op": "jobCancel", "result": null } | { "op": "outputStamp", "result": OutputStamp | null } | { "op": "exportPdf", "result": Exported } | { "op": "exportZip", "result": Exported } | { "op": "outputsFresh", "result": boolean } | { "op": "cleanOutputs", "result": number } | { "op": "templatesList", "result": TemplateList } | { "op": "templateInstantiate", "result": Created } | { "op": "templateWelcome", "result": Created } | { "op": "packageAddInteractive", "result": string } | { "op": "exportBundle", "result": JobStarted } | { "op": "exportPreview", "result": JobStarted } | { "op": "articleBuild", "result": ArticleServed } | { "op": "forwardSync", "result": ForwardHit } | { "op": "inverseSync", "result": InverseHit } | { "op": "structureOutline", "result": Outline } | { "op": "historyRecord", "result": RecordOutcome } | { "op": "historyList", "result": Array<Revision> } | { "op": "historyRetention", "result": RetentionInfo } | { "op": "historyBatchFiles", "result": Array<BatchFile> } | { "op": "indexOpen", "result": number } | { "op": "indexWatched", "result": null } | { "op": "indexTouch", "result": null } | { "op": "watchStart", "result": null } | { "op": "watchPoll", "result": Array<WatchEvent> } | { "op": "watchStop", "result": null } | { "op": "indexOverlay", "result": null } | { "op": "indexSearch", "result": SearchResult } | { "op": "indexFindFiles", "result": Array<FileMatch> } | { "op": "indexReplacePreview", "result": ReplacePreview } | { "op": "indexReplaceApply", "result": ReplaceApplied } | { "op": "fuzzyRank", "result": Array<Ranked> } | { "op": "indexDefinitionAt", "result": Lookup | null } | { "op": "indexMacros", "result": Array<ProjectMacro> } | { "op": "mainResolve", "result": MainResolution } | { "op": "mainSetAssociation", "result": null } | { "op": "fileRead", "result": string } | { "op": "fileReadBytes", "result": string } | { "op": "fileWrite", "result": null } | { "op": "fileSave", "result": RecordOutcome } | { "op": "fileList", "result": Array<FileEntry> } | { "op": "fileRename", "result": null } | { "op": "fileMkdir", "result": null } | { "op": "fileRemove", "result": null } | { "op": "fileStat", "result": FileStat | null } | { "op": "fileTrash", "result": string } | { "op": "fileUndoTrash", "result": string } | { "op": "eventAppend", "result": null } | { "op": "eventRotate", "result": RotateReport };

export type BlobRequest = { "op": "outputPdfBytes", "params": OutputPdfBytesParams } | { "op": "historyGet", "params": HistoryGetParams } | { "op": "historyRestore", "params": HistoryRestoreParams };

/** Params by operation name, derived from `Request`. */
export type OpParams = { [R in Request as R["op"]]: R["params"] };

/** Results by operation name, derived from `Response`. */
export type OpResult = { [R in Response as R["op"]]: R["result"] };

/** Params by blob name, derived from `BlobRequest`. */
export type BlobParams = { [R in BlobRequest as R["op"]]: R["params"] };
