//! One typed operation contract, which every client calls: the window, agents
//! and the command line. A small `macro_rules!` list names each operation once;
//! it generates the `Request` and `Response` enums,
//! `RequestKind` and [`Attached::call`]. Per operation, hand-written: its params
//! struct and its thin handler into the domain modules.
//!
//! Raw bytes answer through `BlobRequest` and [`Attached::blob`] instead: the same
//! op/params call, its result the bytes themselves rather than JSON.

use crate::{Actor, Attached, Service};

use mfw_papers::bundle::{self, ArticleView, BundleDest, BundleProfile, Export};
use mfw_project::export::{Exported, Refusal};
use mfw_project::fs::{FileStat, Rel};
use mfw_project::history::{FileRevisions, ReplaceUndone};
use mfw_project::mainfile::{MainResolution, MainSource};
use mfw_project::outputs::OutputStamp;
use mfw_project::search::{DEFAULT_HITS, MAX_HITS, Position};
use mfw_project::structure::{Citations, FileGraph, LabelsRefs, OutlineDoc};
use mfw_project::synctex::{ForwardHit, InverseHit};
use mfw_project::templates::{self, Created, TemplateInfo, TemplateList};
use mfw_project::tex::{self, TexRemoval};
use mfw_project::watch::WatchEvent;
use mfw_project::{
    RootId, export, fs, history, live, mainfile, outputs, replace, search, structure, synctex,
    unsaved,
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
use crate::log::{FileOp, KindName, Level, LogEntry, LogKind, PreviewShown, answered, planned};
use crate::session::{ProjectInfo, SessionEvent, SessionInfo};

/// A file moved to the trash.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Trashed {
    /// What `FileUndoTrash` takes to restore it.
    pub token: String,
}

/// What a file's editor holds that is not on disk.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UnsavedText {
    pub text: String,
    /// The text the caller last read from disk, as `FileSave` takes it.
    pub base: String,
}

/// The project a params struct names: its first field, when that is `root_id`.
macro_rules! root_of {
    ($p:ident, root_id $($rest:ident)*) => {
        Some($p.root_id)
    };
    ($p:ident, $($other:ident)*) => {
        None
    };
}

macro_rules! params {
    ($($name:ident { $($(#[$attr:meta])* $field:ident: $ty:ty),* $(,)? }),* $(,)?) => {
        $(#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema, TS)]
        #[serde(rename_all = "camelCase", deny_unknown_fields)]
        pub struct $name {
            $($(#[$attr])* pub $field: $ty),*
        }

        impl $name {
            fn root(&self) -> Option<RootId> {
                root_of!(self, $($field)*)
            }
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
    ProjectCloseParams { root_id: RootId },
    SessionInfoParams {},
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
    FileTrashParams {
        root_id: RootId,
        rel: Rel,
        /// `rel` again: without it the call is refused.
        confirm: Option<Rel>,
    },
    TrashListParams { root_id: RootId },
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
    HistoryRestoreParams {
        root_id: RootId,
        rel: Rel,
        rev: String,
        /// The caller's unsaved text of `rel`, saved before the revision
        /// replaces it. When that is refused, nothing is restored.
        unsaved: Option<UnsavedText>,
    },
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
    TexRemovableParams {},
    TexRemoveParams {},
    BufferSyncParams {
        root_id: RootId,
        rel: Rel,
        /// The caller's unsaved text of `rel`; without it, the caller holds none.
        text: Option<String>,
    },
    LogTailParams {
        /// Only entries with a higher `seq`.
        since: Option<u64>,
        kinds: Option<Vec<KindName>>,
        /// Leaves out the entries below it. A compile that succeeded with
        /// warnings is `info`.
        min_level: Option<Level>,
        /// Only entries about this project.
        root_id: Option<RootId>,
        /// How many entries to return, the newest: 100 when absent. The
        /// session holds 1000.
        max: Option<usize>,
    },
    ViewReportParams {
        /// The file the window shows now.
        rel: Option<Rel>,
        /// Whether the user opened it or switched to it. Without it, it shows
        /// because another one closed.
        #[serde(default)]
        opened: bool,
        /// How its preview took a pdf.
        preview: Option<PreviewShown>,
        /// The project of both. A report does not hold it open.
        root_id: Option<RootId>,
    },
}

/// What a handler that `operations!` lists with `actor`, `client` or
/// `attached` takes of the caller: the actor it stands for, its id, or the client
/// itself, to call another operation. Every operation that changes what a project
/// holds takes one of the last two: the change is the client's.
macro_rules! caller {
    (actor, $attached:expr) => {
        $attached.actor()
    };
    (client, $attached:expr) => {
        $attached.id()
    };
    (attached, $attached:expr) => {
        $attached
    };
}

/// After an operation that took the client or its id, the project it named may have
/// another main file.
macro_rules! operated {
    ($attached:expr, $root:expr, client) => {
        if let Some(root) = $root {
            crate::session::operated($attached.service(), root);
        }
    };
    ($attached:expr, $root:expr, attached) => {
        operated!($attached, $root, client)
    };
    ($attached:expr, $root:expr $(, actor)?) => {};
}

macro_rules! operations {
    (
        json { $($op:ident via $handler:ident($params:ty $(, $caller:ident)?) -> $result:ty),* $(,)? }
        blob { $($blob:ident via $reader:ident($bparams:ty $(, $bcaller:ident)?)),* $(,)? }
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
            fn root(&self) -> Option<RootId> {
                match self {
                    $(Request::$op(p) => p.root()),*
                }
            }
        }

        impl BlobRequest {
            fn root(&self) -> Option<RootId> {
                match self {
                    $(BlobRequest::$blob(p) => p.root()),*
                }
            }
        }

        impl Attached {
            /// Hold the project an operation names, unless this client does.
            fn hold(&self, root: Option<RootId>) -> Result<(), String> {
                if let Some(root) = root {
                    let cx = self.service();
                    crate::session::hold(cx, &cx.project(root)?, self.id(), false);
                }
                Ok(())
            }

            /// Run one operation for this client. Errors are plain strings.
            pub fn call(&self, req: Request) -> Result<Response, String> {
                let (root, plan) = (req.root(), planned(&req));
                let done = caught(|| {
                    if req.kind() != RequestKind::ProjectClose {
                        self.hold(root)?;
                    }
                    match req {
                        $(Request::$op(p) => {
                            let done = $handler(self.service(), p $(, caller!($caller, self))?)
                                .map(Response::$op);
                            operated!(self, root $(, $caller)?);
                            done
                        })*
                    }
                });
                if let Some(plan) = plan {
                    self.log(root, plan, done.as_ref().map(Some));
                }
                done
            }

            /// Run one raw-bytes operation. `HistoryRestore` writes the file
            /// before it answers with the file's bytes; the others only read.
            pub fn blob(&self, req: BlobRequest) -> Result<Vec<u8>, String> {
                let root = req.root();
                let plan = match &req {
                    BlobRequest::HistoryRestore(p) => {
                        let op = FileOp::Restored { rev: p.rev.clone() };
                        Some(LogKind::file(op, vec![p.rel.clone().into()]))
                    }
                    _ => None,
                };
                let done = caught(|| {
                    self.hold(root)?;
                    match req {
                        $(BlobRequest::$blob(p) => {
                            let done = $reader(self.service(), p $(, caller!($bcaller, self))?);
                            operated!(self, root $(, $bcaller)?);
                            done
                        })*
                    }
                });
                if let Some(plan) = plan {
                    self.log(root, plan, done.as_ref().map(|_| None));
                }
                done
            }
        }
    };
}

/// What `work` answers, or an error when it panics: the window waits for the
/// answer of every call. The panic hook logs the panic.
fn caught<T>(work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
        .unwrap_or_else(|_| Err("Maleficium failed here; its log file says where".to_owned()))
}

operations! {
    json {
        ProjectOpen via project_open(ProjectOpenParams, client) -> ProjectInfo,
        ProjectClose via project_close(ProjectCloseParams, client) -> (),
        SessionInfo via session_info(SessionInfoParams) -> SessionInfo,
        MainSet via main_set(MainSetParams) -> MainResolution,
        FileRead via file_read(FileReadParams) -> String,
        FileList via file_list(FileListParams) -> Vec<fs::FileEntry>,
        FileStat via file_stat(FileStatParams) -> Option<FileStat>,
        FileSave via file_save(FileSaveParams, client) -> fs::Saved,
        FileRename via file_rename(FileRenameParams, client) -> (),
        FileTrash via file_trash(FileTrashParams, client) -> Trashed,
        TrashList via trash_list(TrashListParams) -> Vec<fs::TrashEntry>,
        FileUndoTrash via file_undo_trash(FileUndoTrashParams, client) -> String,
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
        DocumentStructure via document_structure(DocumentStructureParams, actor) -> DocumentStructure,
        DefinitionAt via definition_at(DefinitionAtParams) -> Option<Lookup>,
        Macros via macros(MacrosParams) -> Vec<ProjectMacro>,
        SearchText via search_text(SearchTextParams) -> SearchResult,
        SearchFiles via search_files(SearchFilesParams) -> Vec<FileMatch>,
        FuzzyRank via fuzzy_rank(FuzzyRankParams) -> Vec<Ranked>,
        ReplacePreview via replace_preview(ReplacePreviewParams) -> ReplacePreview,
        ReplaceApply via replace_apply(ReplaceApplyParams, client) -> ReplaceApplied,
        ReplaceUndo via replace_undo(ReplaceUndoParams, client) -> ReplaceUndone,
        HistoryList via history_list(HistoryListParams) -> FileRevisions,
        TemplateList via template_list(TemplateListParams) -> TemplateList,
        TemplateCreate via template_create(TemplateCreateParams) -> Created,
        PackageAddInteractive via package_add_interactive(PackageAddInteractiveParams, client) -> String,
        ExportPdf via export_pdf(ExportPdfParams) -> ExportAnswer<Exported>,
        ExportZip via export_zip(ExportZipParams) -> ExportAnswer<Exported>,
        ExportBundle via export_bundle(ExportBundleParams, actor) -> ExportAnswer<JobStarted>,
        ExportPreview via export_preview(ExportPreviewParams, actor) -> JobStarted,
        ArticleBuild via article_build(ArticleBuildParams, actor) -> ArticleView,
        TexRemovable via tex_removable(TexRemovableParams) -> TexRemoval,
        TexRemove via tex_remove(TexRemoveParams) -> (),
        BufferSync via buffer_sync(BufferSyncParams, client) -> (),
        LogTail via log_tail(LogTailParams) -> Vec<LogEntry>,
        ViewReport via view_report(ViewReportParams, actor) -> (),
    }
    blob {
        FileReadBytes via file_read_bytes(FileReadBytesParams),
        OutputPdfBytes via output_pdf_bytes(OutputPdfBytesParams),
        HistoryRestore via history_restore(HistoryRestoreParams, attached),
    }
}

/// What an export to a destination answers.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(untagged)]
pub enum ExportAnswer<T> {
    /// Something is at this path and the request did not say `overwrite`, so
    /// nothing was written.
    Taken {
        taken: String,
    },
    Done(T),
}

impl<T> ExportAnswer<T> {
    fn of(done: Result<T, Refusal>) -> Result<Self, String> {
        match done {
            Ok(done) => Ok(Self::Done(done)),
            Err(Refusal::Taken(out)) => Ok(Self::Taken {
                taken: out.to_string_lossy().into_owned(),
            }),
            Err(Refusal::Failed(why)) => Err(why),
        }
    }
}

impl Response {
    /// The destination that kept an export from writing.
    pub fn taken(&self) -> Option<&str> {
        match self {
            Response::ExportPdf(ExportAnswer::Taken { taken })
            | Response::ExportZip(ExportAnswer::Taken { taken })
            | Response::ExportBundle(ExportAnswer::Taken { taken }) => Some(taken),
            _ => None,
        }
    }
}

impl Attached {
    /// Log how the operation that planned `plan` ended.
    fn log(&self, root: Option<RootId>, plan: LogKind, done: Result<Option<&Response>, &String>) {
        let actor = self.actor();
        let entry = match done {
            Ok(Some(response)) => answered(actor, root, plan, response),
            Ok(None) => Some(LogEntry::new(actor, root, plan)),
            Err(e) => Some(LogEntry::failed(actor, root, plan, e.clone())),
        };
        if let Some(entry) = entry {
            self.service().log().add(entry);
        }
    }
}

fn log_tail(cx: &Service, p: LogTailParams) -> Result<Vec<LogEntry>, String> {
    Ok(cx.log().tail(&p))
}

fn view_report(cx: &Service, p: ViewReportParams, actor: Actor) -> Result<(), String> {
    if let (true, Some(root), Some(rel)) = (p.opened, p.root_id, &p.rel) {
        crate::session::viewed(cx, root, rel);
    }
    let entry = LogEntry::viewing(actor, p.root_id, p.rel, p.preview);
    cx.log().add(entry);
    Ok(())
}

fn project_open(cx: &Service, p: ProjectOpenParams, client: u64) -> Result<ProjectInfo, String> {
    crate::session::open_project(cx, &p.path, client)
}

fn project_close(cx: &Service, p: ProjectCloseParams, client: u64) -> Result<(), String> {
    crate::session::close_project(cx, p.root_id, client);
    Ok(())
}

fn session_info(cx: &Service, _p: SessionInfoParams) -> Result<SessionInfo, String> {
    Ok(crate::session::info(cx))
}

/// Why a compile that names no file is refused.
const NO_MAIN_FILE: &str = "no main file: no .tex file has a \\documentclass. Use Set as Main File or Compile This File, or name a file as `mainRel`";

fn compile_start(cx: &Service, p: CompileStartParams, actor: Actor) -> Result<JobStarted, String> {
    let main = match p.main_rel {
        Some(rel) => rel.into(),
        None => {
            let project = &cx.project(p.root_id)?;
            // An agent may have written it just now, and no watcher told yet.
            live::walk_again(project);
            let main = crate::session::main_file(cx, project).rel;
            main.ok_or(NO_MAIN_FILE)?
        }
    };
    crate::compile::start(cx, p.root_id, &main, actor)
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
    crate::compile::clean(cx, p.root_id, &p.main_rel)
}

fn export_pdf(cx: &Service, p: ExportPdfParams) -> Result<ExportAnswer<Exported>, String> {
    let project = &cx.project(p.root_id)?;
    let main = structure::main_of(project, &p.main_rel)?;
    let done = export::pdf(project, &main, &p.dest, p.overwrite);
    ExportAnswer::of(done.map(|(mut exported, written)| {
        exported.warning = outdated(cx, project, &main, written)
            .then(|| format!("this PDF is older than the last compile of {main}"));
        exported
    }))
}

fn export_zip(cx: &Service, p: ExportZipParams) -> Result<ExportAnswer<Exported>, String> {
    ExportAnswer::of(export::zip(&cx.project(p.root_id)?, &p.dest, p.overwrite))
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

fn package_add_interactive(
    cx: &Service,
    p: PackageAddInteractiveParams,
    client: u64,
) -> Result<String, String> {
    mfw_papers::package::add(&cx.project(p.root_id)?, &cx.owns().by(client), &p.main_rel)
}

fn export_bundle(
    cx: &Service,
    p: ExportBundleParams,
    actor: Actor,
) -> Result<ExportAnswer<JobStarted>, String> {
    let export = Export::Bundle(BundleDest {
        path: p.dest,
        profile: p.profile,
        overwrite: p.overwrite,
    });
    let started = crate::compile::start_export(cx, p.root_id, &p.main_rel, export, actor);
    ExportAnswer::of(started)
}

fn export_preview(
    cx: &Service,
    p: ExportPreviewParams,
    actor: Actor,
) -> Result<JobStarted, String> {
    let export = Export::Preview { open: p.open };
    Ok(crate::compile::start_export(
        cx,
        p.root_id,
        &p.main_rel,
        export,
        actor,
    )?)
}

fn article_build(cx: &Service, p: ArticleBuildParams, actor: Actor) -> Result<ArticleView, String> {
    let project = &cx.project(p.root_id)?;
    let cancel = cx.exit_token();
    let mut log = crate::log::install(cx, actor, p.root_id, cancel);
    bundle::article_page(project, cx.engine(), &p.main_rel, cancel, &mut |i| log(&i))
}

fn tex_removable(cx: &Service, _p: TexRemovableParams) -> Result<TexRemoval, String> {
    tex::removable(cx.engine())
}

/// Blocks until the files are deleted: adapters call it off their event loop.
fn tex_remove(cx: &Service, _p: TexRemoveParams) -> Result<(), String> {
    tex::remove(cx.engine())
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
        None => structure::outline_of(&cx.project(p.root_id)?, &p.rel),
    }
}

fn file_graph(cx: &Service, p: FileGraphParams) -> Result<FileGraph, String> {
    structure::file_graph(&cx.project(p.root_id)?, &p.main_rel)
}

fn labels_refs(cx: &Service, p: LabelsRefsParams) -> Result<LabelsRefs, String> {
    structure::labels_refs(&cx.project(p.root_id)?, &p.main_rel)
}

fn citations(cx: &Service, p: CitationsParams) -> Result<Citations, String> {
    structure::citations(&cx.project(p.root_id)?, &p.main_rel)
}

fn document_structure(
    cx: &Service,
    p: DocumentStructureParams,
    actor: Actor,
) -> Result<DocumentStructure, String> {
    crate::document::document_structure(cx, p.root_id, &p.main_rel, actor)
}

fn definition_at(cx: &Service, p: DefinitionAtParams) -> Result<Option<Lookup>, String> {
    let at = Position {
        rel: p.rel.into(),
        line: p.line,
        col: p.col,
        text: p.text,
    };
    search::definition(&cx.project(p.root_id)?, &at, p.main_rel.as_deref())
}

fn macros(cx: &Service, p: MacrosParams) -> Result<Vec<ProjectMacro>, String> {
    Ok(search::macros(&cx.project(p.root_id)?))
}

fn search_text(cx: &Service, p: SearchTextParams) -> Result<SearchResult, String> {
    search::search(
        &cx.project(p.root_id)?,
        &p.query,
        p.main_rel.as_deref(),
        p.max.unwrap_or(DEFAULT_HITS).min(MAX_HITS),
    )
}

fn search_files(cx: &Service, p: SearchFilesParams) -> Result<Vec<FileMatch>, String> {
    Ok(search::find_files(
        &cx.project(p.root_id)?,
        &p.name,
        p.max.unwrap_or(search::MAX_FILE_MATCHES),
    ))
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
        cx.plans(),
        &p.query,
        &p.replacement,
        p.main_rel.as_deref(),
    )
}

fn paths(rels: Vec<Rel>) -> Vec<Utf8UnixPathBuf> {
    rels.into_iter().map(Into::into).collect()
}

fn replace_apply(
    cx: &Service,
    p: ReplaceApplyParams,
    client: u64,
) -> Result<ReplaceApplied, String> {
    replace::apply(
        &cx.project(p.root_id)?,
        &cx.owns().by(client),
        cx.plans(),
        &p.token,
        &paths(p.keep_open),
    )
}

fn replace_undo(cx: &Service, p: ReplaceUndoParams, client: u64) -> Result<ReplaceUndone, String> {
    replace::undo(
        &cx.project(p.root_id)?,
        &cx.owns().by(client),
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

/// The revision is read first: the save may push it out of history.
fn history_restore(
    cx: &Service,
    p: HistoryRestoreParams,
    by: &Attached,
) -> Result<Vec<u8>, String> {
    let project = &cx.project(p.root_id)?;
    let bytes = history::get(project, &p.rel, &p.rev)?;
    if let Some(UnsavedText { text, base }) = p.unsaved {
        by.call(Request::FileSave(FileSaveParams {
            root_id: p.root_id,
            rel: p.rel.clone(),
            text,
            base: Some(base),
        }))?;
    }
    history::restore(project, &cx.owns().by(by.id()), &p.rel, &bytes)?;
    Ok(bytes)
}

fn buffer_sync(cx: &Service, p: BufferSyncParams, client: u64) -> Result<(), String> {
    unsaved::lay(&cx.project(p.root_id)?, client, &p.rel, p.text)
}

fn main_set(cx: &Service, p: MainSetParams) -> Result<MainResolution, String> {
    let project = &cx.project(p.root_id)?;
    mainfile::set_association(project, &p.rel)?;
    Ok(crate::session::main_file(cx, project))
}

fn file_read(cx: &Service, p: FileReadParams) -> Result<String, String> {
    fs::read_text(&cx.project(p.root_id)?, &p.rel)
}

fn file_read_bytes(cx: &Service, p: FileReadBytesParams) -> Result<Vec<u8>, String> {
    fs::read_bytes(&cx.project(p.root_id)?, &p.rel)
}

fn file_save(cx: &Service, p: FileSaveParams, client: u64) -> Result<fs::Saved, String> {
    fs::save(
        &cx.project(p.root_id)?,
        &cx.owns().by(client),
        &p.rel,
        p.text.as_bytes(),
        p.base.as_deref().map(str::as_bytes),
    )
}

fn file_list(cx: &Service, p: FileListParams) -> Result<Vec<fs::FileEntry>, String> {
    fs::list_dir(&cx.project(p.root_id)?, &p.rel)
}

fn file_rename(cx: &Service, p: FileRenameParams, client: u64) -> Result<(), String> {
    let project = &cx.project(p.root_id)?;
    fs::rename_path(project, &cx.owns().by(client), &p.old_rel, &p.new_rel)?;
    if let Err(e) = mainfile::follow_rename(project, &p.old_rel, &p.new_rel) {
        let what = format!("the main file does not follow its rename: {e}");
        cx.problem(Some(p.root_id), what);
    }
    Ok(())
}

fn file_stat(cx: &Service, p: FileStatParams) -> Result<Option<FileStat>, String> {
    fs::stat_path(&cx.project(p.root_id)?, &p.rel)
}

fn file_trash(cx: &Service, p: FileTrashParams, client: u64) -> Result<Trashed, String> {
    let project = &cx.project(p.root_id)?;
    let token = fs::trash_file(project, &cx.owns().by(client), &p.rel, p.confirm.as_deref())?;
    Ok(Trashed { token })
}

fn trash_list(cx: &Service, p: TrashListParams) -> Result<Vec<fs::TrashEntry>, String> {
    fs::list_trash(&cx.project(p.root_id)?)
}

fn file_undo_trash(cx: &Service, p: FileUndoTrashParams, client: u64) -> Result<String, String> {
    fs::undo_trash(&cx.project(p.root_id)?, &cx.owns().by(client), &p.token)
}

/// The generated TypeScript module for the operation contract
/// (`src/lib/generated/api.ts`). Payload types owned elsewhere are imported
/// from their own modules; only the service's own types are declared here.
pub fn typescript() -> String {
    let cfg = ts_rs::Config::new().with_large_int("number");
    let mut decls = vec![
        fs::Rel::decl(&cfg),
        RootId::decl(&cfg),
        crate::session::Watch::decl(&cfg),
        ProjectInfo::decl(&cfg),
        crate::session::SessionProject::decl(&cfg),
        crate::ClientKind::decl(&cfg),
        crate::session::ClientInfo::decl(&cfg),
        SessionInfo::decl(&cfg),
        Exported::decl(&cfg),
        ExportAnswer::<Exported>::decl(&cfg),
        OutputStamp::decl(&cfg),
        OutputInfo::decl(&cfg),
        crate::compile::LastCompile::decl(&cfg),
        fs::FileEntry::decl(&cfg),
        FileStat::decl(&cfg),
        fs::Saved::decl(&cfg),
        Trashed::decl(&cfg),
        UnsavedText::decl(&cfg),
        fs::TrashEntry::decl(&cfg),
        FileRevisions::decl(&cfg),
        history::Revision::decl(&cfg),
        history::RetentionInfo::decl(&cfg),
        history::BatchFile::decl(&cfg),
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
        tex::TexInstall::decl(&cfg),
        tex::TexFiles::decl(&cfg),
        tex::TexStep::decl(&cfg),
        TexRemoval::decl(&cfg),
        crate::compile::JobStatus::decl(&cfg),
        crate::compile::Progress::decl(&cfg),
        crate::compile::CompileOutcome::decl(&cfg),
        crate::compile::ExportOutcome::decl(&cfg),
        crate::compile::JobOutcome::decl(&cfg),
        JobRecord::decl(&cfg),
        SessionEvent::decl(&cfg),
        crate::session::JobKind::decl(&cfg),
        crate::compile::JobInfo::decl(&cfg),
        crate::compile::JobState::decl(&cfg),
        LogEntry::decl(&cfg),
        Level::decl(&cfg),
        LogKind::decl(&cfg),
        KindName::decl(&cfg),
        crate::log::SessionWhat::decl(&cfg),
        PreviewShown::decl(&cfg),
        crate::log::CompileWhat::decl(&cfg),
        FileOp::decl(&cfg),
        crate::log::ExportWhat::decl(&cfg),
        Actor::decl(&cfg),
        crate::compile::CompileFailure::decl(&cfg),
        BundleProfile::decl(&cfg),
        bundle::BundleWarningKind::decl(&cfg),
        bundle::BundleWarning::decl(&cfg),
        bundle::BundleExported::decl(&cfg),
        bundle::ArticleAnchor::decl(&cfg),
        ArticleView::decl(&cfg),
        mfw_project::watch::WatchChange::decl(&cfg),
        WatchEvent::decl(&cfg),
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
         import type { BufferEdit, FileMatch, GraphEdge, Lookup, ProjectMacro, Query, Ranked, ReplaceApplied, ReplacePreview, SearchResult } from './index';\n\
         import type { CompilePhase, Diagnostic, Finding, MissingDependency, OutlineEntry } from './structure';\n",
    );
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
    use crate::testing::call;
    use crate::{ClientKind, ServiceConfig};
    use serde_json::json;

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
            ExportBundle ExportPdf ExportPreview ExportZip \
            FileGraph FileList FileRead FileReadBytes FileRename FileSave \
            FileStat FileTrash FileUndoTrash FuzzyRank HistoryList \
            HistoryRestore JobCancel \
            JobPoll LabelsRefs LogTail Macros MainSet Outline OutputInfo \
            OutputPdfBytes OutputsClean PackageAddInteractive ProjectClose ProjectOpen ReplaceApply \
            ReplacePreview ReplaceUndo SearchFiles SearchText SessionInfo SyncForward \
            SyncInverse TemplateCreate TemplateList TexRemovable TexRemove TrashList ViewReport";
        assert_eq!(have, want.split_whitespace().collect::<Vec<_>>());
    }

    #[test]
    fn a_call_round_trips_through_json() {
        let cx = &Service::new(ServiceConfig::scratch()).attach(ClientKind::Window, "window");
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

    /// A restore keeps the caller's unsaved text in history and gives the
    /// revision asked for, also one that saving that text pushes out. When the
    /// text is refused, the file and its history stay as they are.
    #[test]
    fn a_restore_over_unsaved_text_keeps_both() {
        let cx = &Service::new(ServiceConfig::scratch());
        let dir = &crate::testing::folder("restore-unsaved");
        let file = &dir.join("a.tex");
        std::fs::write(file, "v0").unwrap();
        let p = &cx.open(&dir.to_string_lossy()).unwrap();
        let window = &cx.attach(ClientKind::Window, "window");
        let rel = typed_path::Utf8UnixPath::new("a.tex");
        // As many revisions as a file keeps, "v0" the oldest.
        let cap = history::retention(p).max_revisions_per_file;
        for n in 1..cap {
            let base = format!("v{}", n - 1);
            let save = json!({"rootId": p.id(), "rel": rel, "text": format!("v{n}"), "base": base});
            call(window, "fileSave", save);
        }
        let texts = || -> Vec<_> {
            let kept = history::list(p, rel).into_iter();
            let text = |r: history::Revision| history::get(p, rel, &r.rev).unwrap();
            kept.map(|r| String::from_utf8(text(r)).unwrap()).collect()
        };
        let (full, last) = (texts(), format!("v{}", cap - 1));
        assert_eq!((full.len(), &*full[0]), (cap as usize, &*last));
        assert_eq!(full.last().unwrap(), "v0");
        let oldest = history::list(p, rel).pop().unwrap().rev;
        let restore = |base: &str| {
            let unsaved = json!({"text": "typed", "base": base});
            let params = json!({"rootId": p.id(), "rel": rel, "rev": oldest, "unsaved": unsaved});
            let restore = json!({"op": "historyRestore", "params": params});
            window.blob(serde_json::from_value(restore).unwrap())
        };

        let why = restore("stale").unwrap_err();
        assert!(why.starts_with("changed on disk"), "{why}");
        assert_eq!(std::fs::read_to_string(file).unwrap(), last);
        assert_eq!(texts(), full);

        assert_eq!(restore(&last).unwrap(), b"v0");
        assert_eq!(std::fs::read(file).unwrap(), b"v0");
        assert_eq!(texts()[..2], ["typed", &*last]);
        assert!(!texts().contains(&"v0".to_owned()), "pushed out");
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
        let agent = cx.attach(ClientKind::Agent, "agent");
        let dir = mfw_project::test_scratch::dir("api-defaults");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.tex"), "x\n".repeat(MAX_HITS + 5)).unwrap();
        let id = cx.open(&dir.to_string_lossy()).unwrap().id();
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
        let cx = &Service::new(ServiceConfig::scratch()).attach(ClientKind::Window, "window");
        let id = "0".repeat(32);
        for (op, params) in [
            ("fileList", serde_json::json!({"rootId": id})),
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
