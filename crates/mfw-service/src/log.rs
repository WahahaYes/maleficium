//! The log: one entry for each thing the session did or saw. An entry goes to
//! the log file, to the newest ones held for [`Log::tail`], and to the
//! subscribers. It names files and never holds their text.

use std::collections::VecDeque;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

use mfw_papers::bundle::{BundleProfile, Export};
use mfw_project::Dirs;
use mfw_project::RootId;
use mfw_project::fs::Rel;
use mfw_project::proc::CancelToken;
use mfw_project::tex::{Install, TexStep};
use mfw_project::watch::{WatchChange, WatchEvent};
use mfw_structure::{Diagnostic, Finding, MissingDependency, Severity};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use typed_path::Utf8UnixPathBuf;

use crate::api::{ExportAnswer, LogTailParams, Request, Response};
use crate::compile::{CompileFailure, CompileOutcome, JobOutcome, JobStatus};
use crate::session::{Bus, SessionEvent};
use crate::{Actor, Service};

/// How many entries a session holds, the newest.
const HELD: usize = 1000;
/// How many entries a tail returns when it names no `max`.
const DEFAULT_TAIL: usize = 100;
/// How many problems, prechecks or files an entry lists.
const LISTED: usize = 50;
/// How many files a message names.
const NAMED: usize = 3;
/// The size past which a new log file is started.
const FULL: u64 = 5 * 1024 * 1024;

/// One thing that happened.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    /// Its place in the session's log, from 1; 0 for a crash.
    pub seq: u64,
    /// Milliseconds since the Unix epoch.
    pub at: u64,
    pub level: Level,
    /// Whoever asked for it; the app for what nobody did.
    pub actor: Actor,
    /// The project it is about.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub root_id: Option<RootId>,
    pub kind: LogKind,
    /// Why it failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
    /// All of it in a sentence.
    pub message: String,
}

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
    TS,
)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Info,
    Warn,
    Error,
}

/// What an entry is about.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum LogKind {
    Session {
        what: SessionWhat,
    },
    Compile {
        /// None was made for a refused compile.
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        job: Option<String>,
        /// Root-relative; none when a refused compile named none.
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(as = "Option<String>", optional)]
        main: Option<Utf8UnixPathBuf>,
        what: CompileWhat,
    },
    File {
        op: FileOp,
        /// The files, root-relative: the first 50. The message counts them all.
        #[ts(as = "Vec<String>")]
        rels: Vec<Utf8UnixPathBuf>,
    },
    Export {
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        job: Option<String>,
        /// Root-relative; none for a zip.
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(as = "Option<String>", optional)]
        main: Option<Utf8UnixPathBuf>,
        what: ExportWhat,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SessionWhat {
    Started {
        version: String,
        pid: u32,
        data_dir: String,
    },
    /// The app ended as it started, with nobody to tell.
    CannotStart {
        reason: String,
    },
    /// A thread of the app panicked.
    Crashed {
        message: String,
        /// The source file's name and the line.
        location: String,
    },
    ProjectOpened {
        path: String,
    },
    ProjectClosed,
    MainSet {
        #[ts(as = "String")]
        rel: Utf8UnixPathBuf,
    },
    AgentConnected {
        name: String,
    },
    AgentLeft {
        name: String,
    },
    Updated,
    TexInstalling,
    /// Or not: the message says that it was cancelled, or `error` why it failed.
    TexInstalled,
    WatchUnavailable {
        reason: String,
    },
    /// Something failed that no operation or job answers for.
    Problem {
        message: String,
    },
    /// What the window shows: a file in the editor, or how the preview took a pdf.
    Viewing {
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        rel: Option<Rel>,
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        preview: Option<PreviewShown>,
    },
}

/// How the window's preview took the pdf of the main file `main`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum PreviewShown {
    Ok {
        main: Rel,
        /// Which writing of the pdf it is.
        stamp: String,
    },
    Failed {
        main: Rel,
        error: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum CompileWhat {
    Started {
        /// The first 50.
        prechecks: Vec<Finding>,
    },
    Finished {
        status: JobStatus,
        secs: f64,
        /// The first 50.
        problems: Vec<Diagnostic>,
        /// How many problems are left out.
        more: usize,
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        missing: Option<MissingDependency>,
    },
    /// No job was made.
    Refused,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum FileOp {
    Saved,
    Created,
    Renamed {
        #[ts(as = "String")]
        to: Utf8UnixPathBuf,
    },
    Trashed,
    Untrashed,
    Restored {
        rev: String,
    },
    Replaced {
        /// None was made when it failed.
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        batch: Option<String>,
        /// How many matches.
        count: u32,
    },
    ReplaceUndone {
        batch: String,
    },
    /// By something outside the session. No files: some changes were missed.
    ChangedOnDisk,
    /// Changed from outside while a client held unsaved text of them.
    Conflict,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ExportWhat {
    Pdf {
        dest: String,
    },
    Zip {
        dest: String,
    },
    Bundle {
        dest: String,
        profile: BundleProfile,
        /// How many widgets and bytes it holds; none when nothing was exported.
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        widgets: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        bytes: Option<u64>,
    },
    Preview,
}

/// A [`LogKind`] by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub enum KindName {
    Session,
    Compile,
    File,
    Export,
}

/// `all` in words, the first [`NAMED`] by name.
fn names<T: std::fmt::Display>(all: &[T]) -> String {
    let named: Vec<String> = all.iter().take(NAMED).map(T::to_string).collect();
    let named = named.join(", ");
    match all.len().saturating_sub(NAMED) {
        0 => named,
        more => format!("{named} and {more} more"),
    }
}

fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

impl LogKind {
    fn name(&self) -> KindName {
        match self {
            LogKind::Session { .. } => KindName::Session,
            LogKind::Compile { .. } => KindName::Compile,
            LogKind::File { .. } => KindName::File,
            LogKind::Export { .. } => KindName::Export,
        }
    }

    pub(crate) fn file(op: FileOp, rels: Vec<Utf8UnixPathBuf>) -> Self {
        LogKind::File { op, rels }
    }

    /// What to say of it: that it happened, in a sentence, and what was tried,
    /// as the start of a sentence that says how it ended.
    fn said(&self) -> (String, String) {
        match self {
            LogKind::Session { what } => {
                let done = match what {
                    SessionWhat::Started { version, .. } => format!("Maleficium {version} started"),
                    SessionWhat::CannotStart { reason } => {
                        format!("Maleficium cannot start: {reason}")
                    }
                    SessionWhat::Crashed { message, location } => {
                        format!("Maleficium crashed: {message} at {location}")
                    }
                    SessionWhat::ProjectOpened { path } => format!("Opened {path}"),
                    SessionWhat::ProjectClosed => "Closed the project".to_owned(),
                    SessionWhat::MainSet { rel } => {
                        let tried = format!("Choice of {rel} as the main file");
                        return (format!("The main file is {rel}"), tried);
                    }
                    SessionWhat::AgentConnected { name } => format!("Agent connected: {name}"),
                    SessionWhat::AgentLeft { name } => format!("Agent left: {name}"),
                    SessionWhat::Updated => "Maleficium was updated".to_owned(),
                    SessionWhat::TexInstalling => "Downloading the TeX files".to_owned(),
                    SessionWhat::TexInstalled => {
                        let tried = "Install of the TeX files".to_owned();
                        return ("Installed the TeX files".to_owned(), tried);
                    }
                    SessionWhat::WatchUnavailable { reason } => {
                        format!("Changes on disk are not noticed: {reason}")
                    }
                    SessionWhat::Problem { message } => {
                        format!("Something went wrong: {message}")
                    }
                    SessionWhat::Viewing { rel, preview } => match (preview, rel) {
                        (Some(PreviewShown::Ok { main, .. }), _)
                        | (Some(PreviewShown::Failed { main, .. }), _) => {
                            let main = main.as_str();
                            let tried = format!("Preview of {main}");
                            return (format!("Showing the PDF of {main}"), tried);
                        }
                        (None, Some(rel)) => format!("Viewing {}", rel.as_str()),
                        (None, None) => "No file is open".to_owned(),
                    },
                };
                (done.clone(), done)
            }
            LogKind::Compile { main, what, .. } => {
                let main = main.as_deref().map_or("the document", |m| m.as_str());
                let done = match what {
                    CompileWhat::Finished {
                        secs,
                        problems,
                        more,
                        ..
                    } => {
                        let of = |s| problems.iter().filter(|d| d.severity == s).count();
                        let found: Vec<String> =
                            [(Severity::Error, "error"), (Severity::Warning, "warning")]
                                .into_iter()
                                .filter(|(s, _)| of(*s) > 0)
                                .map(|(s, what)| count(of(s), what))
                                .collect();
                        let colon = if found.is_empty() { "" } else { ": " };
                        let found = found.join(", ");
                        let rest = match more {
                            0 => String::new(),
                            more => format!(" and {more} more"),
                        };
                        format!("Compiled {main} in {secs:.1} s{colon}{found}{rest}")
                    }
                    CompileWhat::Started { .. } | CompileWhat::Refused => {
                        format!("Compiling {main}")
                    }
                };
                (done, format!("Compile of {main}"))
            }
            LogKind::File { op, rels } => {
                let files = names(rels);
                let of = || count(rels.len(), "file");
                let (done, tried) = match op {
                    FileOp::Saved => (format!("Saved {files}"), "Save of"),
                    FileOp::Created if rels.is_empty() => {
                        ("Created a project".to_owned(), "Creation of a project")
                    }
                    FileOp::Created => (format!("Created {files}"), "Creation of"),
                    FileOp::Renamed { to } => (format!("Renamed {files} to {to}"), "Rename of"),
                    FileOp::Trashed => (format!("Deleted {files}"), "Delete of"),
                    FileOp::Untrashed if rels.is_empty() => {
                        ("Brought back a file".to_owned(), "Undo of a delete")
                    }
                    FileOp::Untrashed => (format!("Brought back {files}"), "Undo of the delete of"),
                    FileOp::Restored { .. } => (
                        format!("Restored an earlier version of {files}"),
                        "Restore of an earlier version of",
                    ),
                    FileOp::Replaced { count: n, .. } => {
                        let matches = if *n == 1 { "match" } else { "matches" };
                        (format!("Replaced {n} {matches} in {}", of()), "Replace")
                    }
                    FileOp::ReplaceUndone { .. } => {
                        (format!("Undid a replace in {}", of()), "Undo of a replace")
                    }
                    FileOp::ChangedOnDisk if rels.is_empty() => {
                        let missed = "Changes on disk were missed";
                        (format!("{missed}: any file may have changed"), missed)
                    }
                    FileOp::ChangedOnDisk => (format!("{files} changed on disk"), "Change of"),
                    FileOp::Conflict => {
                        let them = if rels.len() == 1 { "it" } else { "them" };
                        let done = format!("{files} changed on disk while you were editing {them}");
                        (done, "Change of")
                    }
                };
                (done, format!("{tried} {files}").trim_end().to_owned())
            }
            LogKind::Export { main, what, .. } => {
                let main = main.as_deref().map_or("the sources", |m| m.as_str());
                let (how, dest) = match what {
                    ExportWhat::Pdf { dest } | ExportWhat::Zip { dest } => ("", dest),
                    ExportWhat::Bundle { dest, .. } => (" as a web page", dest),
                    ExportWhat::Preview => {
                        let done = format!("Made the browser preview of {main}");
                        return (done, format!("Browser preview of {main}"));
                    }
                };
                let done = format!("Exported {main}{how} to {dest}");
                (done, format!("Export of {main} to {dest}"))
            }
        }
    }

    /// It failed for `reason`, in a sentence.
    fn failed(&self, reason: &str) -> String {
        match self {
            LogKind::Compile {
                what: CompileWhat::Refused,
                ..
            } => format!("Can't compile: {reason}"),
            LogKind::Compile {
                main: Some(main), ..
            } => format!("{main} failed: {reason}"),
            _ => format!("{} failed: {reason}", self.said().1),
        }
    }

    /// Leaves out what an entry does not list.
    fn cut(&mut self) {
        match self {
            LogKind::File { rels, .. } => rels.truncate(LISTED),
            LogKind::Compile { what, .. } => match what {
                CompileWhat::Started { prechecks } => prechecks.truncate(LISTED),
                CompileWhat::Finished { problems, more, .. } => {
                    *more += problems.len().saturating_sub(LISTED);
                    problems.truncate(LISTED);
                }
                CompileWhat::Refused => {}
            },
            LogKind::Session { .. } | LogKind::Export { .. } => {}
        }
    }
}

/// What a job writes, before it ran.
impl From<&Export> for ExportWhat {
    fn from(export: &Export) -> Self {
        match export {
            Export::Bundle(b) => ExportWhat::Bundle {
                dest: b.path.clone(),
                profile: b.profile,
                widgets: None,
                bytes: None,
            },
            Export::Page(_) => ExportWhat::Preview,
        }
    }
}

/// An entry gets its `seq` as it goes into the log.
impl LogEntry {
    /// `kind` happened.
    pub(crate) fn new(actor: Actor, root: Option<RootId>, kind: LogKind) -> Self {
        Self {
            seq: 0,
            at: mfw_project::now_ms(),
            level: Level::Info,
            actor,
            root_id: root,
            message: kind.said().0,
            error: None,
            kind,
        }
    }

    /// The session did or saw `what` by itself.
    pub(crate) fn session(root: Option<RootId>, what: SessionWhat) -> Self {
        Self::new(Actor::App, root, LogKind::Session { what })
    }

    /// The window shows the file `rel`, or its preview took a pdf as `preview` says.
    pub(crate) fn viewing(
        actor: Actor,
        root: Option<RootId>,
        rel: Option<Rel>,
        mut preview: Option<PreviewShown>,
    ) -> Self {
        let failed = match &mut preview {
            Some(PreviewShown::Failed { error, .. }) => {
                *error = first_line(error);
                Some(error.clone())
            }
            _ => None,
        };
        let what = SessionWhat::Viewing { rel, preview };
        let kind = LogKind::Session { what };
        match failed {
            Some(reason) => Self::failed(actor, root, kind, reason),
            None => Self::new(actor, root, kind),
        }
    }

    /// `kind` was tried and failed for `reason`.
    pub(crate) fn failed(
        actor: Actor,
        root: Option<RootId>,
        kind: LogKind,
        reason: String,
    ) -> Self {
        Self {
            level: Level::Error,
            message: kind.failed(&reason),
            error: Some(reason),
            ..Self::new(actor, root, kind)
        }
    }

    pub(crate) fn warn(mut self) -> Self {
        self.level = Level::Warn;
        self
    }

    /// Adds `more` to the end of the message.
    fn say(mut self, more: &str) -> Self {
        self.message.push_str(more);
        self
    }

    /// Files changed from outside the session.
    pub(crate) fn changed_on_disk(root: RootId, changes: Vec<WatchEvent>) -> Self {
        let named: Vec<String> = changes
            .iter()
            .map(|c| match c.change {
                WatchChange::Delete => format!("{} (deleted)", c.rel),
                WatchChange::Create | WatchChange::Modify => c.rel.to_string(),
            })
            .collect();
        let rels = changes.into_iter().map(|c| c.rel).collect();
        let kind = LogKind::file(FileOp::ChangedOnDisk, rels);
        let mut entry = Self::new(Actor::App, Some(root), kind);
        if !named.is_empty() {
            entry.message = format!("{} changed on disk", names(&named));
        }
        entry
    }

    /// The job `kind` ended as `outcome` after `secs`.
    pub(crate) fn ended(
        actor: Actor,
        root: RootId,
        mut kind: LogKind,
        outcome: &JobOutcome,
        secs: f64,
    ) -> Self {
        let (mut warnings, root) = (0, Some(root));
        let reason = match outcome {
            JobOutcome::Compile(o) => {
                if let LogKind::Compile { what, .. } = &mut kind {
                    *what = CompileWhat::Finished {
                        status: o.status,
                        secs,
                        problems: o.diagnostics.clone(),
                        more: o.truncated,
                        missing: o.missing.clone(),
                    };
                }
                why(o)
            }
            JobOutcome::Export(o) => {
                if let Some(wrote) = &o.exported {
                    warnings = wrote.warnings.len();
                    if let LogKind::Export {
                        what: ExportWhat::Bundle { widgets, bytes, .. },
                        ..
                    } = &mut kind
                    {
                        (*widgets, *bytes) = (Some(wrote.widgets), Some(wrote.bytes));
                    }
                }
                first_line(&o.message)
            }
        };
        match outcome.status() {
            JobStatus::Cancelled => Self {
                message: format!("{} cancelled", kind.said().1),
                ..Self::new(actor, root, kind)
            },
            JobStatus::Failed | JobStatus::TimedOut => Self::failed(actor, root, kind, reason),
            JobStatus::Success if warnings > 0 => Self::new(actor, root, kind)
                .say(&format!(": {}", count(warnings, "warning")))
                .warn(),
            JobStatus::Success => Self::new(actor, root, kind),
        }
    }
}

/// Logs the install that a run of `actor` in `root` does first, as
/// [`mfw_project::tex::ensure`] tells of it: its start and its end. The process
/// that does the install logs it, not one that waits for it.
pub(crate) fn install(
    cx: &Service,
    actor: Actor,
    root: RootId,
    cancel: &CancelToken,
) -> impl FnMut(&Install<'_>) {
    let mut began = false;
    move |install| {
        let kind = |what| LogKind::Session { what };
        let new = |what| LogEntry::new(actor, Some(root), kind(what));
        let entry = match install {
            Install::At(at) if !began && at.step != TexStep::Waiting => {
                began = true;
                new(SessionWhat::TexInstalling)
            }
            Install::At(_) => return,
            Install::Ended(Ok(())) if began => new(SessionWhat::TexInstalled),
            Install::Ended(Err(_)) if began && cancel.is_cancelled() => {
                let entry = new(SessionWhat::TexInstalled);
                LogEntry {
                    message: format!("{} cancelled", entry.kind.said().1),
                    ..entry
                }
            }
            Install::Ended(Err(why)) if !cancel.is_cancelled() => {
                let kind = kind(SessionWhat::TexInstalled);
                LogEntry::failed(actor, Some(root), kind, why.clone())
            }
            Install::Ended(_) => return,
        };
        cx.log().add(entry);
    }
}

fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or_default().to_owned()
}

/// Why a compile failed: TeX's first error, else the engine's error line, else
/// what the outcome's message says.
fn why(o: &CompileOutcome) -> String {
    let first = o
        .diagnostics
        .iter()
        .find(|d| d.severity == Severity::Error)
        .filter(|_| o.status == JobStatus::Failed)
        .filter(|_| o.failure == Some(CompileFailure::EngineError));
    match first {
        Some(d) => {
            let message = first_line(&d.message);
            let at = d.path.as_ref().map(|p| format!(" ({p}:{})", d.line));
            format!("{message}{}", at.unwrap_or_default())
        }
        None => (o.error_line.clone()).unwrap_or_else(|| first_line(&o.message)),
    }
}

/// What `req` does, when it changes something: the kind of its entry, as far
/// as the call says it. A delete that is not confirmed is only a question.
pub(crate) fn planned(req: &Request) -> Option<LogKind> {
    let file = |op, rel: &mfw_project::fs::Rel| LogKind::file(op, vec![rel.clone().into()]);
    let export = |main: Option<&mfw_project::fs::Rel>, what| LogKind::Export {
        job: None,
        main: main.map(|m| m.clone().into()),
        what,
    };
    Some(match req {
        Request::MainSet(p) => LogKind::Session {
            what: SessionWhat::MainSet {
                rel: p.rel.clone().into(),
            },
        },
        Request::FileSave(p) => {
            let creates = p.base.is_none();
            file(
                if creates {
                    FileOp::Created
                } else {
                    FileOp::Saved
                },
                &p.rel,
            )
        }
        Request::FileRename(p) => {
            let to = p.new_rel.clone().into();
            file(FileOp::Renamed { to }, &p.old_rel)
        }
        Request::FileTrash(p) if p.confirm.as_deref() == Some(&*p.rel) => {
            file(FileOp::Trashed, &p.rel)
        }
        Request::FileUndoTrash(p) => {
            let rel = mfw_project::fs::trashed_rel(&p.token);
            LogKind::file(FileOp::Untrashed, rel.into_iter().collect())
        }
        Request::CompileStart(p) => LogKind::Compile {
            job: None,
            main: p.main_rel.clone().map(Into::into),
            what: CompileWhat::Refused,
        },
        Request::ReplaceApply(_) => {
            let (batch, count) = (None, 0);
            LogKind::file(FileOp::Replaced { batch, count }, Vec::new())
        }
        Request::ReplaceUndo(p) => {
            let batch = p.batch.clone();
            LogKind::file(FileOp::ReplaceUndone { batch }, Vec::new())
        }
        Request::TemplateCreate(_) => LogKind::file(FileOp::Created, Vec::new()),
        Request::PackageAddInteractive(p) => {
            let rel = mfw_papers::package::beside(&p.main_rel);
            LogKind::file(FileOp::Created, vec![rel])
        }
        Request::ExportPdf(p) => {
            let dest = p.dest.clone();
            export(Some(&p.main_rel), ExportWhat::Pdf { dest })
        }
        Request::ExportZip(p) => {
            let dest = p.dest.clone();
            export(None, ExportWhat::Zip { dest })
        }
        Request::ExportBundle(p) => {
            let what = ExportWhat::Bundle {
                dest: p.dest.clone(),
                profile: p.profile,
                widgets: None,
                bytes: None,
            };
            export(Some(&p.main_rel), what)
        }
        Request::ExportPreview(p) => export(Some(&p.main_rel), ExportWhat::Preview),
        _ => return None,
    })
}

/// The entry of an operation that planned `kind` and answered `response`.
/// None for one that started a job, which writes its own, or changed nothing.
pub(crate) fn answered(
    actor: Actor,
    root: Option<RootId>,
    kind: LogKind,
    response: &Response,
) -> Option<LogEntry> {
    let done = |kind| LogEntry::new(actor, root, kind);
    Some(match response {
        // The one who asked decides whether to overwrite.
        _ if response.taken().is_some() => return None,
        Response::CompileStart(_) | Response::ExportBundle(_) | Response::ExportPreview(_) => {
            return None;
        }
        Response::FileSave(saved) => match &saved.lost {
            Some(why) => done(kind)
                .say(&format!(", but not in its history: {why}"))
                .warn(),
            None => done(kind),
        },
        Response::ReplaceApply(r) => {
            let op = FileOp::Replaced {
                batch: Some(r.batch.clone()),
                count: r.replacements,
            };
            let open = r.edits.iter().map(|e| &e.rel);
            let rels = r.written.iter().chain(open).cloned().collect();
            done(LogKind::file(op, rels))
        }
        Response::ReplaceUndo(r) => {
            let LogKind::File { op, .. } = kind else {
                return None;
            };
            let open = r.edits.iter().map(|e| &e.rel);
            let back = r.restored.iter().map(|f| &f.rel);
            let undone = done(LogKind::file(op, back.chain(open).cloned().collect()));
            let left: Vec<_> = r.skipped.iter().map(|s| &s.rel).collect();
            if left.is_empty() {
                undone
            } else {
                undone.say(&format!(", not in {}", names(&left))).warn()
            }
        }
        Response::TemplateCreate(made) if !made.written => return None,
        Response::TemplateCreate(made) => {
            done(LogKind::file(FileOp::Created, vec![made.main.clone()]))
                .say(&format!(" in {}", made.path))
        }
        Response::ExportPdf(ExportAnswer::Done(wrote)) => match &wrote.warning {
            Some(warning) => done(kind).say(&format!(": {warning}")).warn(),
            None => done(kind),
        },
        _ => done(kind),
    })
}

/// The log file under `dirs`.
pub fn file(dirs: &Dirs) -> PathBuf {
    dirs.data().join("maleficium-log").join("log.jsonl")
}

/// Adds `entry` to the file at `path` as one line, in one append, so the
/// lines of several processes do not mix.
fn append(path: &Path, entry: &LogEntry) -> std::io::Result<File> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut line = serde_json::to_string(entry)?;
    line.push('\n');
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(line.as_bytes())?;
    Ok(file)
}

/// Renames a full file to `log.1.jsonl`, over the one before. Where that is
/// refused, as Windows does while a program holds either file without
/// sharing it, the file grows on and the next entry tries again.
///
/// Every session on the data dir writes this file, so one at a time renames
/// it, and the others leave it to that one.
fn start_new(path: &Path) -> std::io::Result<()> {
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path.with_extension("lock"))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Ok(()),
        Err(TryLockError::Error(e)) => return Err(e),
    }
    // Another session may just have renamed it.
    if std::fs::metadata(path).is_ok_and(|m| m.len() > FULL) {
        std::fs::rename(path, path.with_extension("1.jsonl"))?;
    }
    Ok(())
}

/// Says so on stderr. A closed one is no reason to panic, as `eprintln` would.
fn cannot_write(path: &Path, e: &std::io::Error) {
    let _ = writeln!(
        std::io::stderr(),
        "cannot write the log {}: {e}",
        path.display()
    );
}

#[derive(Default)]
struct Held {
    last: u64,
    entries: VecDeque<LogEntry>,
}

/// A session's log.
pub(crate) struct Log {
    /// Its file, which other processes may write too.
    path: PathBuf,
    /// The last write failed.
    failing: AtomicBool,
    held: Mutex<Held>,
    pub(crate) bus: Bus,
}

impl Log {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self {
            path,
            failing: AtomicBool::new(false),
            held: Mutex::default(),
            bus: Bus::default(),
        }
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        mfw_project::lock(&self.held)
    }

    /// Writes and publishes an entry. Call it with no lock held. Two threads'
    /// entries may reach the file and the subscribers out of order; `seq` has it.
    pub(crate) fn add(&self, mut entry: LogEntry) {
        entry.kind.cut();
        {
            let mut held = self.held();
            held.last += 1;
            entry.seq = held.last;
            if held.entries.len() == HELD {
                held.entries.pop_front();
            }
            held.entries.push_back(entry.clone());
        }
        self.write(&entry);
        self.bus.publish(&SessionEvent::Log(entry));
    }

    /// Writes `entry` to the file. A failure costs the file that entry, and is
    /// told once until a write succeeds.
    fn write(&self, entry: &LogEntry) {
        let written = append(&self.path, entry).and_then(|file| {
            if file.metadata()?.len() > FULL {
                drop(file);
                start_new(&self.path)?;
            }
            Ok(())
        });
        let failed = written.is_err();
        if let Err(e) = written
            && !self.failing.load(Ordering::Relaxed)
        {
            cannot_write(&self.path, &e);
        }
        self.failing.store(failed, Ordering::Relaxed);
    }

    /// The newest entries held that `p` asks for, oldest first.
    pub(crate) fn tail(&self, p: &LogTailParams) -> Vec<LogEntry> {
        let held = self.held();
        let asked = held.entries.iter().rev().filter(|e| {
            p.since.is_none_or(|seq| e.seq > seq)
                && p.root_id.is_none_or(|root| e.root_id == Some(root))
                && p.min_level.is_none_or(|level| e.level >= level)
                && p.kinds.as_ref().is_none_or(|k| k.contains(&e.kind.name()))
        });
        let mut tail: Vec<_> = asked.take(p.max.unwrap_or(DEFAULT_TAIL)).cloned().collect();
        tail.reverse();
        tail
    }
}

/// Writes `what` to the log file at `path` as an error, with no session.
fn add_error(path: &Path, what: SessionWhat) {
    let entry = LogEntry {
        level: Level::Error,
        ..LogEntry::session(None, what)
    };
    if let Err(e) = append(path, &entry).and_then(|file| file.sync_all()) {
        cannot_write(path, &e);
    }
}

/// Writes to the log file at `path` why the app cannot start.
pub fn cannot_start(path: &Path, reason: &str) {
    let reason = reason.to_owned();
    add_error(path, SessionWhat::CannotStart { reason });
}

/// Has a panic of any thread written to the log file at `path`, before the
/// panic hook there was runs.
pub fn install_panic_hook(path: PathBuf) {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        let location = panic.location().map_or_else(String::new, |l| {
            // The compiler's own separator, `\` in a build made on Windows.
            let file = l.file().rsplit(['/', '\\']).next().unwrap_or_default();
            format!("{file}:{}", l.line())
        });
        let what = SessionWhat::Crashed {
            // The later lines of a failed assertion show the values.
            message: first_line(panic.payload_as_str().unwrap_or("no message")),
            location,
        };
        add_error(&path, what);
        before(panic);
    }));
}
