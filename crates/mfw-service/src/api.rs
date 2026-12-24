//! One typed operation contract, which the desktop's Tauri commands serve. A
//! small `macro_rules!` list names each
//! operation once; it generates the `Request` and `Response` enums,
//! `RequestKind` and [`Attached::call`]. Per operation, hand-written: its params
//! struct and its thin handler into the domain modules.
//!
//! Raw bytes answer through `BlobRequest` and [`Attached::blob`] instead: the same
//! op/params call, its result the bytes themselves rather than JSON.

use crate::{Attached, Service};

use maleficium_events::{Actor, BusEvent};
use mfw_papers::bundle::{self, ArticleView, BundleDest, BundleProfile, Export};
use mfw_project::export::{Exported, PASS_OVERWRITE};
use mfw_project::fs::{FileStat, Rel};
use mfw_project::history::{FileRevisions, RecordOutcome, ReplaceUndone};
use mfw_project::mainfile::{MainResolution, MainSource};
use mfw_project::outputs::OutputStamp;
use mfw_project::search::{DEFAULT_HITS, MAX_HITS, Position};
use mfw_project::structure::{Citations, FileGraph, LabelsRefs, OutlineDoc};
use mfw_project::synctex::{ForwardHit, InverseHit};
use mfw_project::templates::{self, Created, TemplateInfo, TemplateList};
use mfw_project::watch::WatchEvent;
use mfw_project::{
    RootId, export, fs, history, live, mainfile, outputs, replace, search, structure, synctex,
    watch,
};
use mfw_structure::ProjectMacro;
use mfw_structure::definition::Lookup;
use mfw_structure::replace::{ReplaceApplied, ReplacePreview};
use mfw_structure::search::{FileMatch, Query, Ranked, SearchResult};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use typed_path::Utf8UnixPathBuf;

use crate::compile::{JobRecord, JobStarted, OutputInfo, outdated};
use crate::document::DocumentStructure;
use crate::eventlog::RotateReport;
use crate::session::{ProjectInfo, SessionInfo};

/// A file moved to the trash.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Trashed {
    /// What `FileUndoTrash` takes to restore it.
    pub token: String,
}

macro_rules! params {
    ($($name:ident { $($(#[$attr:meta])* $field:ident: $ty:ty),* $(,)? }),* $(,)?) => {
        $(#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema, TS)]
        #[serde(rename_all = "camelCase", deny_unknown_fields)]
        pub struct $name {
            $($(#[$attr])* pub $field: $ty),*
        })*

        /// The TypeScript declaration of every params struct.
        fn params_decls(cfg: &ts_rs::Config) -> Vec<String> {
            vec![$($name::decl(cfg)),*]
        }
    };
}

params! {
    ProjectOpenParams {
        /// The absolute path of the project folder.
        path: String,
    },
    SessionInfoParams {},
    MainResolveParams { root_id: RootId, opened_abs: Option<String> },
    MainSetParams { root_id: RootId, rel: Rel },
    FileReadParams { root_id: RootId, rel: Rel },
    FileReadBytesParams { root_id: RootId, rel: Rel },
    FileListParams {
        root_id: RootId,
        /// The project's own folder when absent.
        #[serde(default)]
        rel: Rel,
    },
    FileStatParams { root_id: RootId, rel: Rel },
    FileSaveParams {
        root_id: RootId,
        rel: Rel,
        text: String,
        /// The text the caller last read: the save is refused when the disk
        /// holds something else. Without it the save only creates a file.
        base: Option<String>,
    },
    FileRenameParams { root_id: RootId, old_rel: Rel, new_rel: Rel },
    FileMkdirParams { root_id: RootId, rel: Rel },
    FileTrashParams {
        root_id: RootId,
        rel: Rel,
        /// `rel` again: without it the call is refused.
        confirm: Option<Rel>,
    },
    FileUndoTrashParams {
        root_id: RootId,
        /// What the delete returned.
        token: String,
    },
    CompileStartParams {
        root_id: RootId,
        /// The project's main file when absent.
        main_rel: Option<Rel>,
    },
    JobPollParams {
        job: String,
        /// How long to wait for the job to finish, in milliseconds: 0 when
        /// absent, 60000 at most.
        wait_ms: Option<u64>,
        /// How many of a running job's last lines to return, 50 when absent;
        /// a finished job returns every line.
        tail: Option<usize>,
    },
    JobCancelParams { job: String },
    OutputInfoParams {
        root_id: RootId,
        main_rel: Rel,
        /// How many of the engine log's last lines to return.
        log_tail: Option<usize>,
    },
    OutputPdfBytesParams { root_id: RootId, main_rel: Rel },
    OutputsCleanParams { root_id: RootId, main_rel: Rel },
    SyncForwardParams {
        root_id: RootId,
        main_rel: Rel,
        tex_rel: Rel,
        /// 1-based.
        line: u32,
    },
    SyncInverseParams {
        root_id: RootId,
        main_rel: Rel,
        /// 1-based.
        page: u32,
        /// Points (1/72 inch) from the page's left edge.
        x: f32,
        /// Points from the page's top edge.
        y: f32,
    },
    OutlineParams {
        root_id: RootId,
        rel: Rel,
        /// The file's text as the caller holds it, read in place of the
        /// indexed one.
        text: Option<String>,
    },
    FileGraphParams { root_id: RootId, main_rel: Rel },
    LabelsRefsParams { root_id: RootId, main_rel: Rel },
    CitationsParams { root_id: RootId, main_rel: Rel },
    DocumentStructureParams { root_id: RootId, main_rel: Rel },
    DefinitionAtParams {
        root_id: RootId,
        rel: Rel,
        /// 1-based.
        line: u32,
        /// The 0-based UTF-16 column.
        col: u32,
        /// The file's text as the caller holds it, read in place of the
        /// indexed one.
        text: Option<String>,
        /// Inputs resolve from its folder, else from the root.
        main_rel: Option<Rel>,
    },
    MacrosParams { root_id: RootId },
    SearchTextParams {
        root_id: RootId,
        query: Query,
        /// Files of this document rank first.
        main_rel: Option<Rel>,
        /// How many hits to return: 100 when absent, 1000 at most.
        max: Option<usize>,
    },
    SearchFilesParams {
        root_id: RootId,
        /// A fuzzy file name.
        name: String,
        /// How many files to return: 50 when absent.
        max: Option<usize>,
    },
    FuzzyRankParams { query: String, items: Vec<String>, max: Option<usize> },
    ReplacePreviewParams {
        root_id: RootId,
        query: Query,
        /// With a regular expression, `$1` or `${name}` is a group's text.
        replacement: String,
        /// Files of this document rank first.
        main_rel: Option<Rel>,
    },
    ReplaceApplyParams {
        root_id: RootId,
        /// What the preview returned.
        token: String,
        /// Files open in the caller's buffers: their new text comes back
        /// instead of being written.
        #[serde(default)]
        keep_open: Vec<Rel>,
    },
    ReplaceUndoParams {
        root_id: RootId,
        /// What the apply returned.
        batch: String,
        /// Files open in the caller's buffers: their prior text comes
        /// back instead of being written.
        #[serde(default)]
        keep_open: Vec<Rel>,
    },
    HistoryListParams { root_id: RootId, rel: Rel },
    HistoryGetParams { root_id: RootId, rel: Rel, rev: String },
    HistoryRestoreParams { root_id: RootId, rel: Rel, rev: String },
    TemplateListParams {},
    TemplateCreateParams {
        /// A template's id.
        template: String,
        /// The absolute folder the project goes in. Required, except for
        /// `welcome`, which without one goes in the app's data folder.
        parent: Option<String>,
        /// The project's folder name: the template's id when absent.
        name: Option<String>,
    },
    PackageAddInteractiveParams { root_id: RootId, main_rel: Rel },
    ExportPdfParams {
        root_id: RootId,
        main_rel: Rel,
        /// An absolute path outside the project, in a folder that exists.
        dest: String,
        /// Replace what is at `dest`: without it the export is refused there.
        #[serde(default)]
        overwrite: bool,
    },
    ExportZipParams {
        root_id: RootId,
        /// An absolute path outside the project, in a folder that exists.
        dest: String,
        /// Replace what is at `dest`: without it the export is refused there.
        #[serde(default)]
        overwrite: bool,
    },
    ExportBundleParams {
        root_id: RootId,
        main_rel: Rel,
        /// An absolute path outside the project, in a folder that exists.
        dest: String,
        profile: BundleProfile,
        /// Replace what is at `dest`: without it the export is refused there.
        #[serde(default)]
        overwrite: bool,
    },
    ExportPreviewParams {
        root_id: RootId,
        main_rel: Rel,
        /// Open the page in the default browser once it is written.
        open: bool,
    },
    ArticleBuildParams { root_id: RootId, main_rel: Rel },
    BufferSyncParams {
        root_id: RootId,
        rel: Rel,
        /// The caller's unsaved text of `rel`; without it, the caller holds none.
        text: Option<String>,
    },
    IndexOpenParams { root_id: RootId },
    IndexWatchedParams { root_id: RootId, watched: bool },
    IndexTouchParams { root_id: RootId, paths: Vec<String> },
    WatchStartParams { root_id: RootId },
    WatchPollParams { root_id: RootId },
    WatchStopParams { root_id: RootId },
    EventAppendParams { events: Vec<BusEvent> },
    EventRotateParams {},
}

/// What a handler that `operations!` lists with `actor` or `client` takes of
/// the caller: the actor it stands for, or its id.
macro_rules! caller {
    (actor, $attached:expr) => {
        $attached.actor()
    };
    (client, $attached:expr) => {
        $attached.id()
    };
}

macro_rules! operations {
    (
        json { $($op:ident via $handler:ident($params:ty $(, $caller:ident)?) -> $result:ty),* $(,)? }
        blob { $($blob:ident via $reader:ident($bparams:ty)),* $(,)? }
    ) => {
        /// One operation call: which operation plus its params.
        #[derive(Debug, Clone, Serialize, Deserialize, TS)]
        #[serde(tag = "op", content = "params", rename_all = "camelCase")]
        pub enum Request {
            $($op($params)),*
        }

        /// One operation result: which operation plus its payload.
        #[derive(Debug, Clone, Serialize, TS)]
        #[serde(tag = "op", content = "result", rename_all = "camelCase")]
        pub enum Response {
            $($op($result)),*
        }

        /// One raw-bytes call: which blob plus its params.
        #[derive(Debug, Deserialize, TS)]
        #[serde(tag = "op", content = "params", rename_all = "camelCase")]
        pub enum BlobRequest {
            $($blob($bparams)),*
        }

        /// Every operation's name, those that answer in bytes included. It
        /// serializes as the `op` of its request.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
        #[serde(rename_all = "camelCase")]
        pub enum RequestKind {
            $($op,)*
            $($blob,)*
        }

        impl RequestKind {
            pub const ALL: &[RequestKind] = &[
                $(RequestKind::$op,)*
                $(RequestKind::$blob,)*
            ];

            /// The JSON schema of the operation's params, every type inline.
            pub fn params_schema(self) -> serde_json::Value {
                let mut schemas = schemars::generate::SchemaSettings::draft2020_12()
                    .with(|s| s.inline_subschemas = true)
                    .into_generator();
                match self {
                    $(Self::$op => schemas.root_schema_for::<$params>(),)*
                    $(Self::$blob => schemas.root_schema_for::<$bparams>(),)*
                }
                .to_value()
            }
        }

        impl Request {
            pub fn kind(&self) -> RequestKind {
                match self {
                    $(Request::$op(_) => RequestKind::$op),*
                }
            }
        }

        impl Attached {
            /// Run one operation for this client. Errors are plain strings.
            pub fn call(&self, req: Request) -> Result<Response, String> {
                match req {
                    $(Request::$op(p) => {
                        $handler(self.service(), p $(, caller!($caller, self))?)
                            .map(Response::$op)
                    })*
                }
            }

            /// Run one raw-bytes operation. `HistoryRestore` writes the file
            /// before it answers with the file's bytes; the others only read.
            pub fn blob(&self, req: BlobRequest) -> Result<Vec<u8>, String> {
                match req {
                    $(BlobRequest::$blob(p) => $reader(self.service(), p)),*
                }
            }
        }
    };
}

operations! {
    json {
        ProjectOpen via project_open(ProjectOpenParams) -> ProjectInfo,
        SessionInfo via session_info(SessionInfoParams) -> SessionInfo,
        MainResolve via main_resolve(MainResolveParams) -> MainResolution,
        MainSet via main_set(MainSetParams) -> (),
        FileRead via file_read(FileReadParams) -> String,
        FileList via file_list(FileListParams) -> Vec<fs::FileEntry>,
        FileStat via file_stat(FileStatParams) -> Option<FileStat>,
        FileSave via file_save(FileSaveParams) -> RecordOutcome,
        FileRename via file_rename(FileRenameParams) -> (),
        FileMkdir via file_mkdir(FileMkdirParams) -> (),
        FileTrash via file_trash(FileTrashParams) -> Trashed,
        FileUndoTrash via file_undo_trash(FileUndoTrashParams) -> String,
        CompileStart via compile_start(CompileStartParams, actor) -> JobStarted,
        JobPoll via job_poll(JobPollParams) -> JobRecord,
        JobCancel via job_cancel(JobCancelParams) -> (),
        OutputInfo via output_info(OutputInfoParams) -> OutputInfo,
        OutputsClean via outputs_clean(OutputsCleanParams) -> usize,
        SyncForward via sync_forward(SyncForwardParams) -> ForwardHit,
        SyncInverse via sync_inverse(SyncInverseParams) -> InverseHit,
        Outline via outline(OutlineParams) -> OutlineDoc,
        FileGraph via file_graph(FileGraphParams) -> FileGraph,
        LabelsRefs via labels_refs(LabelsRefsParams) -> LabelsRefs,
        Citations via citations(CitationsParams) -> Citations,
        DocumentStructure via document_structure(DocumentStructureParams) -> DocumentStructure,
        DefinitionAt via definition_at(DefinitionAtParams) -> Option<Lookup>,
        Macros via macros(MacrosParams) -> Vec<ProjectMacro>,
        SearchText via search_text(SearchTextParams) -> SearchResult,
        SearchFiles via search_files(SearchFilesParams) -> Vec<FileMatch>,
        FuzzyRank via fuzzy_rank(FuzzyRankParams) -> Vec<Ranked>,
        ReplacePreview via replace_preview(ReplacePreviewParams) -> ReplacePreview,
        ReplaceApply via replace_apply(ReplaceApplyParams) -> ReplaceApplied,
        ReplaceUndo via replace_undo(ReplaceUndoParams) -> ReplaceUndone,
        HistoryList via history_list(HistoryListParams) -> FileRevisions,
        TemplateList via template_list(TemplateListParams) -> TemplateList,
        TemplateCreate via template_create(TemplateCreateParams) -> Created,
        PackageAddInteractive via package_add_interactive(PackageAddInteractiveParams) -> String,
        ExportPdf via export_pdf(ExportPdfParams) -> Exported,
        ExportZip via export_zip(ExportZipParams) -> Exported,
        ExportBundle via export_bundle(ExportBundleParams, actor) -> JobStarted,
        ExportPreview via export_preview(ExportPreviewParams, actor) -> JobStarted,
        ArticleBuild via article_build(ArticleBuildParams) -> ArticleView,
        BufferSync via buffer_sync(BufferSyncParams, client) -> (),
        IndexOpen via index_open(IndexOpenParams, client) -> usize,
        IndexWatched via index_watched(IndexWatchedParams) -> (),
        IndexTouch via index_touch(IndexTouchParams) -> (),
        WatchStart via watch_start(WatchStartParams) -> (),
        WatchPoll via watch_poll(WatchPollParams) -> Vec<WatchEvent>,
        WatchStop via watch_stop(WatchStopParams) -> (),
        EventAppend via event_append(EventAppendParams) -> (),
        EventRotate via event_rotate(EventRotateParams) -> RotateReport,
    }
    blob {
        FileReadBytes via file_read_bytes(FileReadBytesParams),
        OutputPdfBytes via output_pdf_bytes(OutputPdfBytesParams),
        HistoryGet via history_get(HistoryGetParams),
        HistoryRestore via history_restore(HistoryRestoreParams),
    }
}

fn project_open(cx: &Service, p: ProjectOpenParams) -> Result<ProjectInfo, String> {
    crate::session::open_project(cx, &p.path)
}

fn session_info(cx: &Service, _p: SessionInfoParams) -> Result<SessionInfo, String> {
    crate::session::info(cx)
}

fn compile_start(cx: &Service, p: CompileStartParams, actor: Actor) -> Result<JobStarted, String> {
    let main = mainfile::given_or_resolved(&cx.project(p.root_id)?, p.main_rel.map(Into::into))?;
    crate::compile::start(
        cx,
        p.root_id,
        &main,
        crate::compile::COMPILE_TIMEOUT_SECS,
        actor,
    )
}

/// Blocks up to `wait_ms` for a running job: adapters call it off their
/// event loop.
fn job_poll(cx: &Service, p: JobPollParams) -> Result<JobRecord, String> {
    crate::compile::poll(cx, &p.job, p.wait_ms.unwrap_or(0), p.tail.unwrap_or(50))
}

fn job_cancel(cx: &Service, p: JobCancelParams) -> Result<(), String> {
    crate::compile::cancel(cx, &p.job)
}

fn output_info(cx: &Service, p: OutputInfoParams) -> Result<OutputInfo, String> {
    crate::compile::output_info(cx, p.root_id, &p.main_rel, p.log_tail)
}

fn output_pdf_bytes(cx: &Service, p: OutputPdfBytesParams) -> Result<Vec<u8>, String> {
    outputs::output_pdf_bytes(&cx.project(p.root_id)?, &p.main_rel)
}

fn outputs_clean(cx: &Service, p: OutputsCleanParams) -> Result<usize, String> {
    outputs::clean_outputs(&cx.project(p.root_id)?, &p.main_rel)
}

fn export_pdf(cx: &Service, p: ExportPdfParams) -> Result<Exported, String> {
    let project = &cx.project(p.root_id)?;
    let main = structure::main_of(project, &p.main_rel)?;
    let (mut exported, written) = export::pdf(project, &main, &p.dest, p.overwrite)?;
    exported.warning = outdated(cx, p.root_id, &main, written)
        .then(|| format!("this PDF is older than the last compile of {main}"));
    Ok(exported)
}

fn export_zip(cx: &Service, p: ExportZipParams) -> Result<Exported, String> {
    export::zip(&cx.project(p.root_id)?, &p.dest, p.overwrite)
}

fn template_list(_cx: &Service, _p: TemplateListParams) -> Result<TemplateList, String> {
    Ok(templates::list())
}

fn template_create(cx: &Service, p: TemplateCreateParams) -> Result<Created, String> {
    mfw_papers::package::create_project(
        cx.dirs(),
        &p.template,
        p.parent.as_deref(),
        p.name.as_deref(),
    )
}

fn package_add_interactive(cx: &Service, p: PackageAddInteractiveParams) -> Result<String, String> {
    mfw_papers::package::add(&cx.project(p.root_id)?, cx.owns(), &p.main_rel)
}

fn export_bundle(cx: &Service, p: ExportBundleParams, actor: Actor) -> Result<JobStarted, String> {
    let export = Export::Bundle(BundleDest {
        path: p.dest,
        profile: p.profile,
        overwrite: p.overwrite,
    });
    crate::compile::start_export(cx, p.root_id, &p.main_rel, export, actor)
}

fn export_preview(
    cx: &Service,
    p: ExportPreviewParams,
    actor: Actor,
) -> Result<JobStarted, String> {
    let export = Export::Preview { open: p.open };
    crate::compile::start_export(cx, p.root_id, &p.main_rel, export, actor)
}

fn article_build(cx: &Service, p: ArticleBuildParams) -> Result<ArticleView, String> {
    let project = &cx.project(p.root_id)?;
    bundle::article_page(project, cx.engine(), &p.main_rel, cx.exit_token())
}

fn sync_forward(cx: &Service, p: SyncForwardParams) -> Result<ForwardHit, String> {
    synctex::forward(
        &cx.project(p.root_id)?,
        cx.engine(),
        &p.main_rel,
        &p.tex_rel,
        p.line,
    )
}

fn sync_inverse(cx: &Service, p: SyncInverseParams) -> Result<InverseHit, String> {
    synctex::inverse(
        &cx.project(p.root_id)?,
        cx.engine(),
        &p.main_rel,
        p.page,
        p.x,
        p.y,
    )
}

fn outline(cx: &Service, p: OutlineParams) -> Result<OutlineDoc, String> {
    match &p.text {
        Some(text) => Ok(structure::outline_text(&p.rel, text)),
        None => structure::outline_of(&cx.project(p.root_id)?, cx.indexes(), &p.rel),
    }
}

fn file_graph(cx: &Service, p: FileGraphParams) -> Result<FileGraph, String> {
    structure::file_graph(&cx.project(p.root_id)?, cx.indexes(), &p.main_rel)
}

fn labels_refs(cx: &Service, p: LabelsRefsParams) -> Result<LabelsRefs, String> {
    structure::labels_refs(&cx.project(p.root_id)?, cx.indexes(), &p.main_rel)
}

fn citations(cx: &Service, p: CitationsParams) -> Result<Citations, String> {
    structure::citations(&cx.project(p.root_id)?, cx.indexes(), &p.main_rel)
}

fn document_structure(
    cx: &Service,
    p: DocumentStructureParams,
) -> Result<DocumentStructure, String> {
    crate::document::document_structure(cx, p.root_id, &p.main_rel)
}

fn definition_at(cx: &Service, p: DefinitionAtParams) -> Result<Option<Lookup>, String> {
    let at = Position {
        rel: p.rel.into(),
        line: p.line,
        col: p.col,
        text: p.text,
    };
    search::definition(
        &cx.project(p.root_id)?,
        cx.indexes(),
        &at,
        p.main_rel.as_deref(),
    )
}

fn macros(cx: &Service, p: MacrosParams) -> Result<Vec<ProjectMacro>, String> {
    search::macros(&cx.project(p.root_id)?, cx.indexes())
}

fn search_text(cx: &Service, p: SearchTextParams) -> Result<SearchResult, String> {
    search::search(
        &cx.project(p.root_id)?,
        cx.indexes(),
        &p.query,
        p.main_rel.as_deref(),
        p.max.unwrap_or(DEFAULT_HITS).min(MAX_HITS),
    )
}

fn search_files(cx: &Service, p: SearchFilesParams) -> Result<Vec<FileMatch>, String> {
    search::find_files(
        &cx.project(p.root_id)?,
        cx.indexes(),
        &p.name,
        p.max.unwrap_or(search::MAX_FILE_MATCHES),
    )
}

fn fuzzy_rank(_cx: &Service, p: FuzzyRankParams) -> Result<Vec<Ranked>, String> {
    Ok(mfw_structure::search::rank(
        &p.query,
        &p.items,
        p.max.unwrap_or(p.items.len()),
    ))
}

fn replace_preview(cx: &Service, p: ReplacePreviewParams) -> Result<ReplacePreview, String> {
    replace::preview(
        &cx.project(p.root_id)?,
        cx.indexes(),
        cx.plans(),
        &p.query,
        &p.replacement,
        p.main_rel.as_deref(),
    )
}

fn paths(rels: Vec<Rel>) -> Vec<Utf8UnixPathBuf> {
    rels.into_iter().map(Into::into).collect()
}

fn replace_apply(cx: &Service, p: ReplaceApplyParams) -> Result<ReplaceApplied, String> {
    replace::apply(
        &cx.project(p.root_id)?,
        cx.indexes(),
        cx.owns(),
        cx.plans(),
        &p.token,
        &paths(p.keep_open),
    )
}

fn replace_undo(cx: &Service, p: ReplaceUndoParams) -> Result<ReplaceUndone, String> {
    replace::undo(
        &cx.project(p.root_id)?,
        cx.indexes(),
        cx.owns(),
        &p.batch,
        &paths(p.keep_open),
    )
}

fn history_list(cx: &Service, p: HistoryListParams) -> Result<FileRevisions, String> {
    let project = &cx.project(p.root_id)?;
    Ok(FileRevisions {
        revisions: history::list(project, &p.rel),
        retention: history::retention(project),
    })
}

fn history_get(cx: &Service, p: HistoryGetParams) -> Result<Vec<u8>, String> {
    history::get(&cx.project(p.root_id)?, &p.rel, &p.rev)
}

fn history_restore(cx: &Service, p: HistoryRestoreParams) -> Result<Vec<u8>, String> {
    history::restore(&cx.project(p.root_id)?, cx.owns(), &p.rel, &p.rev)
}

fn buffer_sync(cx: &Service, p: BufferSyncParams, client: u64) -> Result<(), String> {
    cx.overlays()
        .set(cx.indexes(), client, (p.root_id, p.rel.into()), p.text)
}

/// The caller starts with no overlays in a project it opens.
fn index_open(cx: &Service, p: IndexOpenParams, client: u64) -> Result<usize, String> {
    let project = &cx.project(p.root_id)?;
    cx.overlays().release(cx.indexes(), client, Some(p.root_id));
    live::open(project, cx.indexes())
}

fn index_watched(cx: &Service, p: IndexWatchedParams) -> Result<(), String> {
    live::set_watched(cx.indexes(), p.root_id, p.watched)
}

fn index_touch(cx: &Service, p: IndexTouchParams) -> Result<(), String> {
    live::touch(&cx.project(p.root_id)?, cx.indexes(), &p.paths)
}

fn watch_start(cx: &Service, p: WatchStartParams) -> Result<(), String> {
    watch::start(
        &cx.project(p.root_id)?,
        cx.watchers(),
        cx.queues(),
        cx.owns(),
        cx.indexes(),
    )
}

fn watch_poll(cx: &Service, p: WatchPollParams) -> Result<Vec<WatchEvent>, String> {
    watch::poll(&cx.project(p.root_id)?, cx.queues())
}

fn watch_stop(cx: &Service, p: WatchStopParams) -> Result<(), String> {
    watch::stop(cx.watchers(), cx.indexes(), p.root_id)
}

fn main_resolve(cx: &Service, p: MainResolveParams) -> Result<MainResolution, String> {
    let project = &cx.project(p.root_id)?;
    Ok(mainfile::resolve(project, p.opened_abs.as_deref()))
}

fn main_set(cx: &Service, p: MainSetParams) -> Result<(), String> {
    mainfile::set_association(&cx.project(p.root_id)?, &p.rel)
}

fn file_read(cx: &Service, p: FileReadParams) -> Result<String, String> {
    fs::read_text(&cx.project(p.root_id)?, &p.rel)
}

fn file_read_bytes(cx: &Service, p: FileReadBytesParams) -> Result<Vec<u8>, String> {
    fs::read_bytes(&cx.project(p.root_id)?, &p.rel)
}

fn file_save(cx: &Service, p: FileSaveParams) -> Result<RecordOutcome, String> {
    fs::save(
        &cx.project(p.root_id)?,
        cx.owns(),
        &p.rel,
        p.text.as_bytes(),
        p.base.as_deref().map(str::as_bytes),
    )
}

fn file_list(cx: &Service, p: FileListParams) -> Result<Vec<fs::FileEntry>, String> {
    fs::list_dir(&cx.project(p.root_id)?, &p.rel)
}

fn file_rename(cx: &Service, p: FileRenameParams) -> Result<(), String> {
    fs::rename_path(&cx.project(p.root_id)?, cx.owns(), &p.old_rel, &p.new_rel)
}

fn file_mkdir(cx: &Service, p: FileMkdirParams) -> Result<(), String> {
    fs::make_dir(&cx.project(p.root_id)?, cx.owns(), &p.rel)
}

fn file_stat(cx: &Service, p: FileStatParams) -> Result<Option<FileStat>, String> {
    fs::stat_path(&cx.project(p.root_id)?, &p.rel)
}

fn file_trash(cx: &Service, p: FileTrashParams) -> Result<Trashed, String> {
    let token = fs::trash_file(
        &cx.project(p.root_id)?,
        cx.owns(),
        &p.rel,
        p.confirm.as_deref(),
    )?;
    Ok(Trashed { token })
}

fn file_undo_trash(cx: &Service, p: FileUndoTrashParams) -> Result<String, String> {
    fs::undo_trash(&cx.project(p.root_id)?, cx.owns(), &p.token)
}

fn event_append(cx: &Service, p: EventAppendParams) -> Result<(), String> {
    crate::eventlog::append(cx, &p.events)
}

fn event_rotate(cx: &Service, _p: EventRotateParams) -> Result<RotateReport, String> {
    crate::eventlog::rotate(cx)
}

/// The generated TypeScript module for the operation contract
/// (`src/lib/generated/api.ts`). Payload types owned elsewhere are imported
/// from their own modules; only the service's own types are declared here.
pub fn typescript() -> String {
    let cfg = ts_rs::Config::new().with_large_int("number");
    let mut decls = vec![
        fs::Rel::decl(&cfg),
        RootId::decl(&cfg),
        crate::session::SessionMode::decl(&cfg),
        ProjectInfo::decl(&cfg),
        SessionInfo::decl(&cfg),
        Exported::decl(&cfg),
        OutputStamp::decl(&cfg),
        OutputInfo::decl(&cfg),
        crate::compile::LastCompile::decl(&cfg),
        fs::FileEntry::decl(&cfg),
        FileStat::decl(&cfg),
        Trashed::decl(&cfg),
        FileRevisions::decl(&cfg),
        ReplaceUndone::decl(&cfg),
        history::ReplaceSkipped::decl(&cfg),
        TemplateInfo::decl(&cfg),
        TemplateList::decl(&cfg),
        Created::decl(&cfg),
        ForwardHit::decl(&cfg),
        InverseHit::decl(&cfg),
        MainResolution::decl(&cfg),
        MainSource::decl(&cfg),
        OutlineDoc::decl(&cfg),
        structure::GraphFile::decl(&cfg),
        FileGraph::decl(&cfg),
        structure::LabelDef::decl(&cfg),
        structure::KeyUse::decl(&cfg),
        LabelsRefs::decl(&cfg),
        structure::BibFile::decl(&cfg),
        Citations::decl(&cfg),
        structure::Diagnostics::decl(&cfg),
        crate::document::Section::decl(&cfg),
        crate::document::Theorem::decl(&cfg),
        crate::document::Equation::decl(&cfg),
        crate::document::Citation::decl(&cfg),
        crate::document::Figure::decl(&cfg),
        crate::document::WidgetRef::decl(&cfg),
        DocumentStructure::decl(&cfg),
        JobStarted::decl(&cfg),
        crate::compile::JobStatus::decl(&cfg),
        crate::compile::Progress::decl(&cfg),
        crate::compile::CompileOutcome::decl(&cfg),
        crate::compile::ExportOutcome::decl(&cfg),
        crate::compile::JobOutcome::decl(&cfg),
        JobRecord::decl(&cfg),
        crate::session::SessionEvent::decl(&cfg),
        crate::session::JobKind::decl(&cfg),
        crate::session::JobUpdate::decl(&cfg),
        bundle::BundleWarningKind::decl(&cfg),
        bundle::BundleWarning::decl(&cfg),
        bundle::BundleExported::decl(&cfg),
        bundle::ArticleAnchor::decl(&cfg),
        ArticleView::decl(&cfg),
        WatchEvent::decl(&cfg),
        RotateReport::decl(&cfg),
    ];
    decls.extend(params_decls(&cfg));
    decls.extend([
        Request::decl(&cfg),
        Response::decl(&cfg),
        BlobRequest::decl(&cfg),
    ]);
    let mut out = String::from(
        "// Generated from crates/mfw-service. Do not edit:\n\
         // change the Rust types, then run\n\
         //   MALEFICIUM_WRITE_TS=1 cargo test\n\n\
         import type { Actor, BatchFile, BundleProfile, BusEvent, CompileFailure, RecordOutcome, RetentionInfo, Revision, WatchChange } from './events';\n\
         import type { BufferEdit, FileMatch, GraphEdge, Lookup, ProjectMacro, Query, Ranked, ReplaceApplied, ReplacePreview, SearchResult } from './index';\n\
         import type { CompileLine, CompilePhase, Diagnostic, Finding, MissingDependency, OutlineEntry } from './structure';\n",
    );
    out.push_str(&format!(
        "\n/** How the refusal of an export that `overwrite` would let through ends. */\n\
         export const PASS_OVERWRITE = {PASS_OVERWRITE:?};\n",
    ));
    for d in decls {
        out.push_str("\nexport ");
        out.push_str(&d);
        out.push('\n');
    }
    out.push_str(
        "\n/** Params by operation name, derived from `Request`. */\n\
         export type OpParams = { [R in Request as R[\"op\"]]: R[\"params\"] };\n\n\
         /** Results by operation name, derived from `Response`. */\n\
         export type OpResult = { [R in Response as R[\"op\"]]: R[\"result\"] };\n\n\
         /** Params by blob name, derived from `BlobRequest`. */\n\
         export type BlobParams = { [R in BlobRequest as R[\"op\"]]: R[\"params\"] };\n",
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ClientKind, ServiceConfig};

    #[test]
    fn typescript_bindings_are_fresh() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src/lib/generated/api.ts");
        let want = typescript();
        if std::env::var_os("MALEFICIUM_WRITE_TS").is_some() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &want).unwrap();
        }
        let have = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            have == want,
            "{} is stale: run MALEFICIUM_WRITE_TS=1 cargo test",
            path.display()
        );
    }

    /// The operations every adapter sees: adding, renaming or cutting one is
    /// a change here.
    #[test]
    fn the_contract_is_exactly_these_operations() {
        let mut have: Vec<String> = RequestKind::ALL.iter().map(|k| format!("{k:?}")).collect();
        have.sort();
        let want = "ArticleBuild BufferSync Citations CompileStart DefinitionAt DocumentStructure \
            EventAppend EventRotate ExportBundle ExportPdf ExportPreview ExportZip \
            FileGraph FileList FileMkdir FileRead FileReadBytes FileRename FileSave \
            FileStat FileTrash FileUndoTrash FuzzyRank HistoryGet HistoryList \
            HistoryRestore IndexOpen IndexTouch IndexWatched JobCancel \
            JobPoll LabelsRefs Macros MainResolve MainSet Outline OutputInfo \
            OutputPdfBytes OutputsClean PackageAddInteractive ProjectOpen ReplaceApply \
            ReplacePreview ReplaceUndo SearchFiles SearchText SessionInfo SyncForward \
            SyncInverse TemplateCreate TemplateList WatchPoll WatchStart WatchStop";
        assert_eq!(have, want.split_whitespace().collect::<Vec<_>>());
    }

    #[test]
    fn a_call_round_trips_through_json() {
        let cx = &Service::new(ServiceConfig::scratch()).attach(ClientKind::Window);
        let req = Request::TemplateList(TemplateListParams {});
        assert_eq!(req.kind(), RequestKind::TemplateList);
        let json = serde_json::to_value(&req).unwrap();
        assert_eq!(json["op"], "templateList");
        let back: Request = serde_json::from_value(json).unwrap();
        let resp = cx.call(back).unwrap();
        assert!(matches!(resp, Response::TemplateList(_)));
        let v = serde_json::to_value(&resp).unwrap();
        assert_eq!(v["op"], "templateList");
    }

    /// Params take their own fields and no others, an optional one may be
    /// left out, and their schema says both.
    #[test]
    fn params_refuse_unknown_fields_and_describe_themselves() {
        let id = "0".repeat(32);
        let start = |v| serde_json::from_value::<CompileStartParams>(v);
        assert!(
            start(serde_json::json!({"rootId": id}))
                .unwrap()
                .main_rel
                .is_none()
        );
        let e = start(serde_json::json!({"rootId": id, "main": "a.tex"})).unwrap_err();
        assert!(e.to_string().contains("mainRel"), "{e}");
        let query = serde_json::json!({"pattern": "a", "wholeWrod": true});
        let search = serde_json::json!({"rootId": id, "query": query});
        let e = serde_json::from_value::<SearchTextParams>(search).unwrap_err();
        assert!(e.to_string().contains("wholeWord"), "{e}");
        let schema = RequestKind::FileRename.params_schema();
        assert_eq!(schema["additionalProperties"], false);
        assert_eq!(
            schema["required"],
            serde_json::json!(["rootId", "oldRel", "newRel"])
        );
        assert_eq!(schema["properties"]["oldRel"]["type"], "string");
    }

    /// A list needs no folder to list the project's own. A search that names
    /// no `max` answers the default, and none answers more than the cap.
    #[test]
    fn a_list_defaults_to_the_root_and_a_search_is_capped() {
        let cx = &Service::new(ServiceConfig::scratch());
        let agent = cx.attach(ClientKind::Agent);
        let dir = mfw_project::test_scratch::dir("api-defaults");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.tex"), "x\n".repeat(MAX_HITS + 5)).unwrap();
        let id = cx.roots().open(&dir.to_string_lossy()).unwrap();
        let ask = |op: RequestKind, params: serde_json::Value| {
            let req = serde_json::json!({"op": op, "params": params});
            agent.call(serde_json::from_value(req).unwrap()).unwrap()
        };
        let list = ask(RequestKind::FileList, serde_json::json!({"rootId": id}));
        let Response::FileList(entries) = list else {
            panic!("{list:?}");
        };
        assert_eq!(entries.len(), 1);
        for (max, hits) in [(None, DEFAULT_HITS), (Some(400_000), MAX_HITS)] {
            let found = ask(
                RequestKind::SearchText,
                serde_json::json!({"rootId": id, "query": {"pattern": "x"}, "max": max}),
            );
            let Response::SearchText(found) = found else {
                panic!("{found:?}");
            };
            assert_eq!(found.hits as usize, hits);
            assert_eq!(found.truncated as usize, MAX_HITS + 5 - hits);
        }
    }

    #[test]
    fn an_unknown_root_is_refused_without_naming_a_path() {
        let cx = &Service::new(ServiceConfig::scratch()).attach(ClientKind::Window);
        let id = "0".repeat(32);
        for (op, params) in [
            ("indexOpen", serde_json::json!({"rootId": id})),
            (
                "articleBuild",
                serde_json::json!({"rootId": id, "mainRel": "main.tex"}),
            ),
        ] {
            let req = serde_json::json!({"op": op, "params": params});
            let e = cx.call(serde_json::from_value(req).unwrap()).unwrap_err();
            assert!(!e.is_empty() && !e.contains('/'), "{op}: {e}");
        }
    }
}
