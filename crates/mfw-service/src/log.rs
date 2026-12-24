//! The log: one entry for each thing the session did or saw. An entry goes to
//! the log file, to the newest ones held for [`Log::tail`], and to the
//! subscribers. It names files and never holds their text.

use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use mfw_papers::bundle::{BundleProfile, Export};
use mfw_project::Dirs;
use mfw_project::RootId;
use mfw_project::engine::FAILED;
use mfw_project::watch::{WatchChange, WatchEvent};
use mfw_structure::{Diagnostic, Finding, MissingDependency, Severity};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use typed_path::Utf8UnixPathBuf;

use crate::Actor;
use crate::api::{LogTailParams, Request, Response};
use crate::compile::{CompileFailure, CompileOutcome, ExportOutcome, JobStatus};
use crate::session::{Bus, SessionEvent};

/// How many entries a session holds, the newest.
const HELD: usize = 1000;
/// How many entries a tail returns when it names no `max`.
const DEFAULT_TAIL: usize = 100;
/// How many problems, prechecks or files an entry lists.
const LISTED: usize = 50;
/// How many files a message names.
const NAMED: usize = 3;
/// The size past which a hosted session starts a new log file.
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
    pub root: Option<RootId>,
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
    WatchUnavailable {
        reason: String,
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
    Mkdir,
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

    /// The export `job` of `main`, before it wrote anything.
    pub(crate) fn export(job: Option<String>, main: Utf8UnixPathBuf, export: &Export) -> Self {
        let what = match export {
            Export::Bundle(b) => ExportWhat::Bundle {
                dest: b.path.clone(),
                profile: b.profile,
                widgets: None,
                bytes: None,
            },
            Export::Preview { .. } => ExportWhat::Preview,
        };
        let main = Some(main);
        LogKind::Export { job, main, what }
    }

    /// It happened, in a sentence.
    fn done(&self) -> String {
        match self {
            LogKind::Session { what } => match what {
                SessionWhat::Started { version, .. } => format!("Maleficium {version} started"),
                SessionWhat::Crashed { message, location } => {
                    format!("Maleficium crashed: {message} at {location}")
                }
                SessionWhat::ProjectOpened { path } => format!("Opened {path}"),
                SessionWhat::ProjectClosed => "Closed the project".to_owned(),
                SessionWhat::MainSet { rel } => format!("The main file is {rel}"),
                SessionWhat::AgentConnected { name } => format!("Agent connected: {name}"),
                SessionWhat::AgentLeft { name } => format!("Agent left: {name}"),
                SessionWhat::Updated => "Maleficium was updated: restart it".to_owned(),
                SessionWhat::WatchUnavailable { reason } => {
                    format!("Changes on disk are not noticed: {reason}")
                }
            },
            LogKind::Compile { main, what, .. } => {
                let main = main.as_deref().map_or("the document", |m| m.as_str());
                match what {
                    CompileWhat::Finished { secs, problems, .. } => {
                        let of = |s| problems.iter().filter(|d| d.severity == s).count();
                        let found: Vec<String> =
                            [(Severity::Error, "error"), (Severity::Warning, "warning")]
                                .into_iter()
                                .filter(|(s, _)| of(*s) > 0)
                                .map(|(s, what)| count(of(s), what))
                                .collect();
                        let colon = if found.is_empty() { "" } else { ": " };
                        format!("Compiled {main} in {secs:.1} s{colon}{}", found.join(", "))
                    }
                    CompileWhat::Started { .. } | CompileWhat::Refused => {
                        format!("Compiling {main}")
                    }
                }
            }
            LogKind::File { op, rels } => {
                let files = names(rels);
                match op {
                    FileOp::Saved => format!("Saved {files}"),
                    FileOp::Created => format!("Created {files}"),
                    FileOp::Renamed { to } => format!("Renamed {files} to {to}"),
                    FileOp::Trashed => format!("Deleted {files}"),
                    FileOp::Untrashed => format!("Brought back {files}"),
                    FileOp::Restored { .. } => format!("Restored an earlier version of {files}"),
                    FileOp::Replaced { count: n, .. } => {
                        let matches = if *n == 1 { "match" } else { "matches" };
                        format!("Replaced {n} {matches} in {}", count(rels.len(), "file"))
                    }
                    FileOp::ReplaceUndone { .. } => {
                        format!("Undid a replace in {}", count(rels.len(), "file"))
                    }
                    FileOp::Mkdir => format!("Made the folder {files}"),
                    FileOp::ChangedOnDisk if rels.is_empty() => {
                        "Changes on disk were missed: any file may have changed".to_owned()
                    }
                    FileOp::ChangedOnDisk => format!("{files} changed on disk"),
                    FileOp::Conflict => {
                        let them = if rels.len() == 1 { "it" } else { "them" };
                        format!("{files} changed on disk while you were editing {them}")
                    }
                }
            }
            LogKind::Export { main, what, .. } => {
                let main = main.as_deref().map_or("the sources", |m| m.as_str());
                match what {
                    ExportWhat::Pdf { dest } | ExportWhat::Zip { dest } => {
                        format!("Exported {main} to {dest}")
                    }
                    ExportWhat::Bundle { dest, .. } => {
                        format!("Exported {main} as a web page to {dest}")
                    }
                    ExportWhat::Preview => format!("Made the browser preview of {main}"),
                }
            }
        }
    }

    /// What was tried, as the start of a sentence that says how it ended.
    fn tried(&self) -> String {
        match self {
            LogKind::Session { what } => match what {
                SessionWhat::MainSet { rel } => format!("Choice of {rel} as the main file"),
                _ => self.done(),
            },
            LogKind::Compile { main, .. } => {
                format!("Compile of {}", names(main.as_slice()))
            }
            LogKind::File { op, rels } => {
                let files = names(rels);
                match op {
                    FileOp::Saved => format!("Save of {files}"),
                    FileOp::Created if rels.is_empty() => "Creation of a project".to_owned(),
                    FileOp::Created => format!("Creation of {files}"),
                    FileOp::Renamed { .. } => format!("Rename of {files}"),
                    FileOp::Trashed => format!("Delete of {files}"),
                    FileOp::Untrashed if rels.is_empty() => "Undo of a delete".to_owned(),
                    FileOp::Untrashed => format!("Undo of the delete of {files}"),
                    FileOp::Restored { .. } => {
                        format!("Restore of an earlier version of {files}")
                    }
                    FileOp::Replaced { .. } => "Replace".to_owned(),
                    FileOp::ReplaceUndone { .. } => "Undo of a replace".to_owned(),
                    FileOp::Mkdir => format!("Creation of the folder {files}"),
                    FileOp::ChangedOnDisk | FileOp::Conflict => self.done(),
                }
            }
            LogKind::Export { main, what, .. } => {
                let main = main.as_deref().map_or("the sources", |m| m.as_str());
                match what {
                    ExportWhat::Pdf { dest }
                    | ExportWhat::Zip { dest }
                    | ExportWhat::Bundle { dest, .. } => format!("Export of {main} to {dest}"),
                    ExportWhat::Preview => format!("Browser preview of {main}"),
                }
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
            _ => format!("{} failed: {reason}", self.tried()),
        }
    }

    /// Leaves out what an entry does not list.
    fn cut(&mut self) {
        match self {
            LogKind::File { rels, .. } => rels.truncate(LISTED),
            LogKind::Compile { what, .. } => match what {
                CompileWhat::Started { prechecks } => prechecks.truncate(LISTED),
                CompileWhat::Finished { problems, more, .. } => {
                    *more = problems.len().saturating_sub(LISTED);
                    problems.truncate(LISTED);
                }
                CompileWhat::Refused => {}
            },
            LogKind::Session { .. } | LogKind::Export { .. } => {}
        }
    }
}

/// An entry that is not in the log yet.
#[derive(Debug)]
pub(crate) struct Draft {
    level: Level,
    actor: Actor,
    root: Option<RootId>,
    kind: LogKind,
    error: Option<String>,
    message: String,
}

impl Draft {
    /// `kind` happened.
    pub(crate) fn new(actor: Actor, root: Option<RootId>, kind: LogKind) -> Self {
        Self {
            level: Level::Info,
            actor,
            root,
            message: kind.done(),
            error: None,
            kind,
        }
    }

    /// The session did or saw `what` by itself.
    pub(crate) fn session(root: Option<RootId>, what: SessionWhat) -> Self {
        Self::new(Actor::App, root, LogKind::Session { what })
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

    /// `kind` was cancelled.
    fn cancelled(actor: Actor, root: RootId, kind: LogKind) -> Self {
        Self {
            message: format!("{} cancelled", kind.tried()),
            ..Self::new(actor, Some(root), kind)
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
        let deleted = |c: &WatchEvent| c.change == WatchChange::Delete;
        let gone = changes.iter().filter(|c| deleted(c)).count();
        let all_gone = gone > 0 && gone == changes.len();
        let named: Vec<String> = changes
            .iter()
            .map(|c| match deleted(c) && !all_gone {
                true => format!("{} (deleted)", c.rel),
                false => c.rel.to_string(),
            })
            .collect();
        let rels = changes.into_iter().map(|c| c.rel).collect();
        let kind = LogKind::file(FileOp::ChangedOnDisk, rels);
        let mut draft = Self::new(Actor::App, Some(root), kind);
        if gone > 0 {
            let what = if all_gone { "deleted" } else { "changed" };
            draft.message = format!("{} {what} on disk", names(&named));
        }
        draft
    }

    /// The compile `job` of `main` ended as `o` after `secs`.
    pub(crate) fn compiled(
        actor: Actor,
        root: RootId,
        job: &str,
        main: Utf8UnixPathBuf,
        o: &CompileOutcome,
        secs: f64,
    ) -> Self {
        let kind = LogKind::Compile {
            job: Some(job.to_owned()),
            main: Some(main),
            what: CompileWhat::Finished {
                status: o.status,
                secs,
                problems: o.diagnostics.clone(),
                more: 0,
                missing: o.missing.clone(),
            },
        };
        match o.status {
            JobStatus::Cancelled => Self::cancelled(actor, root, kind),
            JobStatus::Running | JobStatus::Success => Self::new(actor, Some(root), kind),
            JobStatus::Failed | JobStatus::TimedOut => {
                Self::failed(actor, Some(root), kind, why(o))
            }
        }
    }

    /// The export job `kind` ended as `o`.
    pub(crate) fn exported(actor: Actor, root: RootId, kind: LogKind, o: &ExportOutcome) -> Self {
        let Some(wrote) = &o.exported else {
            return match o.status {
                JobStatus::Cancelled => Self::cancelled(actor, root, kind),
                _ => Self::failed(actor, Some(root), kind, first_line(&o.message)),
            };
        };
        let mut kind = kind;
        if let LogKind::Export {
            what: ExportWhat::Bundle { widgets, bytes, .. },
            ..
        } = &mut kind
        {
            (*widgets, *bytes) = (Some(wrote.widgets), Some(wrote.bytes));
        }
        let draft = Self::new(actor, Some(root), kind);
        match wrote.warnings.len() {
            0 => draft,
            n => draft.say(&format!(": {}", count(n, "warning"))).warn(),
        }
    }
}

fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or_default().to_owned()
}

/// Why a compile failed: TeX's first error, else what the outcome's message
/// says. Of the engine's output only a line that is an error counts: the
/// others may quote the document.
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
        None => match o.message.strip_prefix(FAILED) {
            Some(output) => {
                let is_error = |l: &&str| {
                    ["error: ", "! ", "the engine "]
                        .iter()
                        .any(|e| l.starts_with(e))
                };
                let error = output.lines().find(is_error);
                error.unwrap_or("the engine named no error").to_owned()
            }
            None => first_line(&o.message),
        },
    }
}

/// What `req` does, when it changes something: the kind of its entry, as far
/// as the call says it.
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
        Request::FileMkdir(p) => file(FileOp::Mkdir, &p.rel),
        Request::FileTrash(p) => file(FileOp::Trashed, &p.rel),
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
/// None for one that started a job, which writes its own.
pub(crate) fn answered(
    actor: Actor,
    root: Option<RootId>,
    kind: LogKind,
    response: &Response,
) -> Option<Draft> {
    let draft = |kind| Draft::new(actor, root, kind);
    Some(match response {
        Response::CompileStart(_) | Response::ExportBundle(_) | Response::ExportPreview(_) => {
            return None;
        }
        Response::FileSave(kept) => match kept.reason.and_then(|r| r.lost()) {
            Some(why) => draft(kind)
                .say(&format!(", but not in its history: {why}"))
                .warn(),
            None => draft(kind),
        },
        Response::ReplaceApply(r) => {
            let op = FileOp::Replaced {
                batch: Some(r.batch.clone()),
                count: r.replacements,
            };
            let open = r.edits.iter().map(|e| &e.rel);
            let rels = r.written.iter().chain(open).cloned().collect();
            draft(LogKind::file(op, rels))
        }
        Response::ReplaceUndo(r) => {
            let LogKind::File { op, .. } = kind else {
                return None;
            };
            let open = r.edits.iter().map(|e| &e.rel);
            let back = r.restored.iter().map(|f| &f.rel);
            let undone = draft(LogKind::file(op, back.chain(open).cloned().collect()));
            let left: Vec<_> = r.skipped.iter().map(|s| &s.rel).collect();
            if left.is_empty() {
                undone
            } else {
                undone.say(&format!(", not in {}", names(&left))).warn()
            }
        }
        Response::TemplateCreate(made) => {
            draft(LogKind::file(FileOp::Created, vec![made.main.clone()]))
                .say(&format!(" in {}", made.root))
        }
        Response::ExportPdf(wrote) => match &wrote.warning {
            Some(warning) => draft(kind).say(&format!(": {warning}")).warn(),
            None => draft(kind),
        },
        _ => draft(kind),
    })
}

/// Where the entries go, besides the session's own memory.
#[derive(Debug, Clone)]
pub enum LogSink {
    /// The file at `path`, which other processes may write too.
    File { path: PathBuf },
    /// Nowhere.
    Memory,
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

#[derive(Default)]
struct Held {
    last: u64,
    entries: VecDeque<LogEntry>,
}

/// A session's log.
pub(crate) struct Log {
    sink: LogSink,
    /// Whether this session may rename the file, as the one that does.
    hosted: bool,
    /// Held to rename the file.
    renaming: Mutex<()>,
    /// The last write failed.
    failing: AtomicBool,
    held: Mutex<Held>,
    pub(crate) bus: Bus,
}

impl Log {
    pub(crate) fn new(sink: LogSink, hosted: bool) -> Self {
        Self {
            sink,
            hosted,
            renaming: Mutex::default(),
            failing: AtomicBool::new(false),
            held: Mutex::default(),
            bus: Bus::default(),
        }
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Writes and publishes an entry. Call it with no lock held. Two threads'
    /// entries may reach the file and the subscribers out of order; `seq` has it.
    pub(crate) fn add(&self, draft: Draft) {
        let mut kind = draft.kind;
        kind.cut();
        let entry = {
            let mut held = self.held();
            held.last += 1;
            let entry = LogEntry {
                seq: held.last,
                at: mfw_project::now_ms(),
                level: draft.level,
                actor: draft.actor,
                root: draft.root,
                kind,
                error: draft.error,
                message: draft.message,
            };
            if held.entries.len() == HELD {
                held.entries.pop_front();
            }
            held.entries.push_back(entry.clone());
            entry
        };
        if let LogSink::File { path } = &self.sink {
            self.write(path, &entry);
        }
        self.bus.publish(&SessionEvent::Log(entry));
    }

    /// Writes `entry` to the file. A failure costs the file that entry, and is
    /// told once until a write succeeds.
    fn write(&self, path: &Path, entry: &LogEntry) {
        let written = append(path, entry).and_then(|file| {
            if self.hosted && file.metadata()?.len() > FULL {
                drop(file);
                self.start_new(path)?;
            }
            Ok(())
        });
        let failed = written.is_err();
        if let Err(e) = written
            && !self.failing.load(Ordering::Relaxed)
        {
            eprintln!("cannot write the log {}: {e}", path.display());
        }
        self.failing.store(failed, Ordering::Relaxed);
    }

    /// Renames a full file to `log.1.jsonl`, over the one before. Where that is
    /// refused, as Windows does while a program holds either file without
    /// sharing it, the file grows on and the next entry tries again.
    fn start_new(&self, path: &Path) -> std::io::Result<()> {
        let _one = self.renaming.lock().unwrap_or_else(PoisonError::into_inner);
        // Another thread may just have renamed it.
        if std::fs::metadata(path).is_ok_and(|m| m.len() > FULL) {
            std::fs::rename(path, path.with_extension("1.jsonl"))?;
        }
        Ok(())
    }

    /// The newest entries held that `p` asks for, oldest first.
    pub(crate) fn tail(&self, p: &LogTailParams) -> Vec<LogEntry> {
        let held = self.held();
        let asked = held.entries.iter().rev().filter(|e| {
            p.since.is_none_or(|seq| e.seq > seq)
                && p.root_id.is_none_or(|root| e.root == Some(root))
                && p.min_level.is_none_or(|level| e.level >= level)
                && p.kinds.as_ref().is_none_or(|k| k.contains(&e.kind.name()))
        });
        let mut tail: Vec<_> = asked.take(p.max.unwrap_or(DEFAULT_TAIL)).cloned().collect();
        tail.reverse();
        tail
    }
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
        let kind = LogKind::Session { what };
        let entry = LogEntry {
            seq: 0,
            at: mfw_project::now_ms(),
            level: Level::Error,
            actor: Actor::App,
            root: None,
            message: kind.done(),
            error: None,
            kind,
        };
        if let Err(e) = append(&path, &entry).and_then(|file| file.sync_all()) {
            eprintln!("cannot write the log {}: {e}", path.display());
        }
        before(panic);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Attached, ClientKind, Service, ServiceConfig};
    use mfw_project::proc::{self, CancelToken, ChildSpec, Ended};
    use serde_json::{Value, json};
    use std::time::{Duration, Instant};

    fn call(by: &Attached, op: &str, params: Value) -> Result<Response, String> {
        by.call(serde_json::from_value(json!({"op": op, "params": params})).unwrap())
    }

    /// An empty scratch folder.
    fn folder(name: &str) -> PathBuf {
        let dir = mfw_project::test_scratch::dir(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The log's entries since it was last asked, as "level actor type/what: message".
    fn news(cx: &Service, seen: &mut u64) -> Vec<String> {
        let asked = serde_json::from_value(json!({"since": *seen, "max": HELD})).unwrap();
        let entries = cx.log().tail(&asked);
        *seen = entries.last().map_or(*seen, |e| e.seq);
        let told = entries.into_iter().map(|e| {
            let v = serde_json::to_value(&e).unwrap();
            let field = if v["kind"]["op"].is_null() {
                "what"
            } else {
                "op"
            };
            let what = v["kind"][field]["type"].as_str().unwrap();
            let (level, actor) = (v["level"].as_str().unwrap(), v["actor"].as_str().unwrap());
            assert_eq!(e.error.is_some(), e.level == Level::Error, "{v}");
            format!("{level} {actor} {what}: {}", e.message)
        });
        told.collect()
    }

    /// Every operation that changes something writes one entry, as the client
    /// that asked: what it did, or that it failed and why. One that only reads
    /// writes none, even when it fails, and no entry holds a file's text.
    #[test]
    fn an_operation_that_changes_something_is_one_entry() {
        let cx = &Service::new(ServiceConfig::scratch());
        let dir = &dunce::canonicalize(folder("log-ops")).unwrap();
        let out = folder("log-ops-out");
        std::fs::write(dir.join("a.tex"), "SECRET one SECRET").unwrap();
        std::fs::write(dir.join("b.tex"), "b").unwrap();
        let window = &cx.attach(ClientKind::Window, "window");
        let agent = &cx.attach(ClientKind::Agent, "claude-code");
        let Ok(Response::ProjectOpen(opened)) = call(window, "projectOpen", json!({"path": dir}))
        else {
            panic!("not opened");
        };
        let seen = &mut 0;
        let version = env!("CARGO_PKG_VERSION");
        assert_eq!(
            news(cx, seen),
            [
                format!("info app started: Maleficium {version} started"),
                "info app agentConnected: Agent connected: claude-code".to_owned(),
                format!("info app projectOpened: Opened {}", dir.display()),
            ]
        );

        let mut run = |by: &Attached, op: &str, params: Value| {
            let mut params = params;
            if op != "templateCreate" {
                params["rootId"] = json!(opened.root_id);
            }
            let answer = call(by, op, params);
            let news = news(cx, seen);
            assert!(news.iter().all(|e| !e.contains("SECRET")), "{news:?}");
            (answer, news)
        };
        let big = format!("SECRET{}", "x".repeat(2 * 1024 * 1024));
        let at = |name: &str| out.join(name).to_string_lossy().into_owned();
        for (by, op, params, told) in [
            (
                agent,
                "fileSave",
                json!({"rel": "a.tex", "text": "SECRET two SECRET", "base": "SECRET one SECRET"}),
                "info agent saved: Saved a.tex",
            ),
            (
                window,
                "fileSave",
                json!({"rel": "a.tex", "text": "x", "base": "old"}),
                "error user saved: Save of a.tex failed: changed on disk: reload or keep your edits first",
            ),
            (
                window,
                "fileSave",
                json!({"rel": "new.tex", "text": "", "base": null}),
                "info user created: Created new.tex",
            ),
            (
                window,
                "fileSave",
                json!({"rel": "new.tex", "text": big, "base": ""}),
                "warn user saved: Saved new.tex, but not in its history: it is over 2 MB",
            ),
            (
                window,
                "fileRename",
                json!({"oldRel": "a.tex", "newRel": "b.tex"}),
                "error user renamed: Rename of a.tex failed: b.tex already exists: move or rename it first",
            ),
            (
                window,
                "fileRename",
                json!({"oldRel": "b.tex", "newRel": "c.tex"}),
                "info user renamed: Renamed b.tex to c.tex",
            ),
            (
                window,
                "fileMkdir",
                json!({"rel": "sec"}),
                "info user mkdir: Made the folder sec",
            ),
            (
                window,
                "mainSet",
                json!({"rel": "a.tex"}),
                "info user mainSet: The main file is a.tex",
            ),
            (
                agent,
                "packageAddInteractive",
                json!({"mainRel": "sec/m.tex"}),
                "info agent created: Created sec/maleficium-interactive.sty",
            ),
            (
                agent,
                "packageAddInteractive",
                json!({"mainRel": "sec/m.tex"}),
                "error agent created: Creation of sec/maleficium-interactive.sty failed: sec/maleficium-interactive.sty already exists; it is left as it is",
            ),
            (
                window,
                "replaceApply",
                json!({"token": "r0"}),
                "error user replaced: Replace failed: unknown or expired replace plan: preview again",
            ),
        ] {
            assert_eq!(run(by, op, params).1, [told]);
        }
        let (_, told) = run(window, "exportZip", json!({"dest": at("a.zip")}));
        let exported = format!("info user zip: Exported the sources to {}", at("a.zip"));
        assert_eq!(told, [exported]);
        let (_, told) = run(window, "exportZip", json!({"dest": at("a.zip")}));
        assert!(told[0].starts_with("error user zip: Export of the sources to "));
        let (made, told) = run(window, "templateCreate", json!({"template": "welcome"}));
        let Ok(Response::TemplateCreate(made)) = made else {
            panic!("{made:?}");
        };
        let created = format!("info user created: Created welcome.tex in {}", made.root);
        assert_eq!(told, [created]);

        // What takes the answer of an earlier call.
        let confirmed = json!({"rel": "c.tex", "confirm": "c.tex"});
        let (gone, told) = run(agent, "fileTrash", confirmed);
        assert_eq!(told, ["info agent trashed: Deleted c.tex"]);
        let Ok(Response::FileTrash(gone)) = gone else {
            panic!("{gone:?}");
        };
        let undo = json!({"token": gone.token});
        for told in [
            "info agent untrashed: Brought back c.tex",
            "error agent untrashed: Undo of the delete of c.tex failed: no longer in the trash: c.tex",
        ] {
            assert_eq!(run(agent, "fileUndoTrash", undo.clone()).1, [told]);
        }
        let plan =
            json!({"query": {"pattern": "SECRET"}, "replacement": "SECRET!", "mainRel": null});
        let (plan, told) = run(agent, "replacePreview", plan);
        assert!(told.is_empty(), "{told:?}");
        let Ok(Response::ReplacePreview(plan)) = plan else {
            panic!("{plan:?}");
        };
        std::fs::remove_file(dir.join("a.tex")).unwrap();
        let (_, told) = run(agent, "replaceApply", json!({"token": plan.token}));
        assert!(
            told[0].starts_with("error agent replaced: Replace failed: "),
            "{told:?}"
        );

        let (gone, told) = run(window, "fileRead", json!({"rel": "gone.tex"}));
        gone.unwrap_err();
        assert!(told.is_empty(), "{told:?}");
    }

    /// A replace names how many matches in how many files, and its undo how
    /// many files it put back. A restored revision is an entry of its file.
    #[test]
    fn a_replace_and_a_restore_are_entries_of_their_files() {
        let cx = &Service::new(ServiceConfig::scratch());
        let dir = folder("log-replace");
        std::fs::write(dir.join("a.tex"), "old old").unwrap();
        std::fs::write(dir.join("b.tex"), "old").unwrap();
        let root = cx.roots().open(&dir.to_string_lossy()).unwrap();
        let agent = &cx.attach(ClientKind::Agent, "agent");
        let plan = json!({"rootId": root, "query": {"pattern": "old"}, "replacement": "new"});
        let Ok(Response::ReplacePreview(plan)) = call(agent, "replacePreview", plan) else {
            panic!("no plan");
        };
        let seen = &mut 0;
        news(cx, seen);
        let apply = json!({"rootId": root, "token": plan.token});
        let Ok(Response::ReplaceApply(done)) = call(agent, "replaceApply", apply) else {
            panic!("not replaced");
        };
        let told = "info agent replaced: Replaced 3 matches in 2 files";
        assert_eq!(news(cx, seen), [told]);
        let undo = json!({"rootId": root, "batch": done.batch});
        call(agent, "replaceUndo", undo).unwrap();
        let told = "info agent replaceUndone: Undid a replace in 2 files";
        assert_eq!(news(cx, seen), [told]);
        for (rev, told) in [
            (
                "1",
                "info agent restored: Restored an earlier version of a.tex",
            ),
            (
                "99",
                "error agent restored: Restore of an earlier version of a.tex failed: the revision is not in history",
            ),
        ] {
            let params = json!({"rootId": root, "rel": "a.tex", "rev": rev});
            let restore = json!({"op": "historyRestore", "params": params});
            let _ = agent.blob(serde_json::from_value(restore).unwrap());
            assert_eq!(news(cx, seen), [told]);
        }
    }

    /// A compile is an entry when it starts and one when it ends, by whoever
    /// started it, or by the app when it had to wait for another. A refused
    /// one is one entry. An export is one entry, at its end.
    #[test]
    fn a_job_is_logged_as_it_ends() {
        let dir = folder("log-jobs");
        let mut config = ServiceConfig::scratch();
        let engine = dir.join("engine");
        std::fs::copy(config.engine.exe.take().unwrap(), &engine).unwrap();
        config.engine.exe = Some(engine.clone());
        let cx = &Service::new(config);
        let paper = dir.join("paper");
        std::fs::create_dir(&paper).unwrap();
        std::fs::write(paper.join("main.tex"), "x").unwrap();
        let errors: Vec<_> = (1..=60)
            .map(|n| json!({"err": format!("error: main.tex:{n}: Undefined control sequence")}))
            .chain([json!({"err": "l.1 SECRET"}), json!({"exit": 1})])
            .collect();
        let pdf = json!({"write": {"path": "{outdir}/main.pdf", "text": "%PDF"}});
        let script = [
            json!({"compile": [{"err": "warning: main.tex:2: Overfull"}, pdf]}),
            json!({"compile": errors}),
            json!({"compile": [{"hang": "pipes-open"}]}),
            json!({"compile": [pdf]}),
            json!({"convert": [{"exit": 1}]}),
        ];
        let script = script.map(|line| line.to_string()).join("\n");
        std::fs::write(paper.join("fake-engine.jsonl"), script).unwrap();
        let root = cx.roots().open(&paper.to_string_lossy()).unwrap();
        let agent = &cx.attach(ClientKind::Agent, "agent");
        call(
            agent,
            "fileStat",
            json!({"rootId": root, "rel": "main.tex"}),
        )
        .unwrap();
        let seen = &mut 0;
        news(cx, seen);
        let start = || {
            let started = call(agent, "compileStart", json!({"rootId": root}));
            let Ok(Response::CompileStart(started)) = started else {
                panic!("{started:?}");
            };
            started.job
        };
        let end = |job: &str| {
            let poll = json!({"job": job, "waitMs": 30_000});
            let Ok(Response::JobPoll(record)) = call(agent, "jobPoll", poll) else {
                panic!("no record");
            };
            record.outcome.expect("it ended")
        };
        // Seconds vary.
        let mut told = || -> Vec<String> {
            let digits = |c: char| c.is_ascii_digit() || c == '.';
            let timeless = |e: String| match e.split_once(" in ") {
                Some((what, rest)) => format!("{what} in N{}", rest.trim_start_matches(digits)),
                None => e,
            };
            news(cx, seen).into_iter().map(timeless).collect()
        };

        end(&start());
        let started = "info agent started: Compiling main.tex";
        let good = "info agent finished: Compiled main.tex in N s: 1 warning";
        assert_eq!(told(), [started, good]);
        end(&start());
        let bad = "error agent finished: main.tex failed: Undefined control sequence (main.tex:1)";
        assert_eq!(told(), [started, bad]);
        let last = |name: &str| {
            let asked = json!({"kinds": [name], "max": 1, "rootId": root});
            let last = cx.log().tail(&serde_json::from_value(asked).unwrap());
            serde_json::to_value(&last[0]).unwrap()
        };
        let failed = last("compile");
        let what = &failed["kind"]["what"];
        assert_eq!(what["problems"].as_array().unwrap().len(), 50);
        assert_eq!(what["more"], 10);
        assert!(!failed.to_string().contains("SECRET"), "{failed}");

        let runs = || std::fs::read_to_string(paper.join("fake-engine.count-compile")).unwrap();
        let hanging = start();
        let t0 = Instant::now();
        while runs() != "3" && t0.elapsed().as_secs() < 10 {
            std::thread::sleep(Duration::from_millis(10));
        }
        std::fs::write(paper.join("main.tex"), "y").unwrap();
        let queued = start();
        assert_ne!(hanging, queued);
        call(agent, "jobCancel", json!({"job": hanging})).unwrap();
        end(&hanging);
        end(&queued);
        let on_disk = |e: &String| !e.contains("OnDisk");
        let mut heard = told();
        heard.retain(on_disk);
        let cancelled = "info agent finished: Compile of main.tex cancelled";
        let waited = "info app finished: Compiled main.tex in N s";
        assert_eq!(heard, [started, cancelled, started, waited]);

        let dest = dir.join("web").to_string_lossy().into_owned();
        let bundle =
            json!({"rootId": root, "mainRel": "main.tex", "dest": dest, "profile": "folder"});
        let Ok(Response::ExportBundle(job)) = call(agent, "exportBundle", bundle) else {
            panic!("no export");
        };
        end(&job.job);
        let mut heard = told();
        heard.retain(on_disk);
        let export = format!("error agent bundle: Export of main.tex to {dest} failed: ");
        assert!(
            heard.len() == 1 && heard[0].starts_with(&export),
            "{heard:?}"
        );

        let mut bytes = std::fs::read(&engine).unwrap();
        bytes.push(0);
        std::fs::write(dir.join("engine.new"), bytes).unwrap();
        std::fs::rename(dir.join("engine.new"), &engine).unwrap();
        call(agent, "compileStart", json!({"rootId": root})).unwrap_err();
        assert_eq!(
            told(),
            [
                "warn app updated: Maleficium was updated: restart it",
                "error agent refused: Can't compile: Maleficium was updated while running: restart it",
            ]
        );
    }

    /// What changes from outside is one entry for each batch, and a warning
    /// when a client holds other text of the file. Once a project's folder is
    /// replaced the log says that nothing more is noticed.
    #[test]
    fn changes_from_outside_are_logged() {
        let cx = &Service::new(ServiceConfig::scratch());
        let dir = &folder("log-watch");
        for name in ["a.tex", "b.tex"] {
            std::fs::write(dir.join(name), "x").unwrap();
        }
        let window = &cx.attach(ClientKind::Window, "window");
        let open = call(window, "projectOpen", json!({"path": dir}));
        let Ok(Response::ProjectOpen(open)) = open else {
            panic!("{open:?}");
        };
        let typed = json!({"rootId": open.root_id, "rel": "a.tex", "text": "typed"});
        call(window, "bufferSync", typed).unwrap();
        let seen = &mut 0;
        news(cx, seen);
        // Waits for the entry `want`, and returns those before it.
        let mut until = |want: &str| {
            let (t0, mut heard) = (Instant::now(), Vec::new());
            while !heard.iter().any(|e| e == want) {
                assert!(t0.elapsed().as_secs() < 20, "no {want}: {heard:?}");
                std::thread::sleep(Duration::from_millis(20));
                heard.extend(news(cx, seen));
            }
            heard
        };
        std::fs::write(dir.join("b.tex"), "y").unwrap();
        let heard = until("info app changedOnDisk: b.tex changed on disk");
        assert!(heard.iter().all(|e| !e.contains("conflict")), "{heard:?}");
        std::fs::write(dir.join("a.tex"), "y").unwrap();
        until("warn app conflict: a.tex changed on disk while you were editing it");
        std::fs::remove_file(dir.join("b.tex")).unwrap();
        until("info app changedOnDisk: b.tex deleted on disk");

        let moved = folder("log-watch-moved");
        std::fs::rename(dir, moved.join("away")).unwrap();
        std::fs::create_dir(dir).unwrap();
        std::fs::write(dir.join("c.tex"), "x").unwrap();
        crate::session::last_change(cx, open.root_id);
        until(
            "warn app watchUnavailable: Changes on disk are not noticed: the project folder was moved or replaced",
        );
    }

    /// A hosted session starts a new file once the old one is past 5 MB, and
    /// keeps one old file; any other session only adds to it. A log that
    /// cannot be written fails nothing.
    #[test]
    fn a_full_log_file_is_renamed_by_the_hosted_session_alone() {
        for (hosted, starts) in [(false, false), (true, true)] {
            let mut config = ServiceConfig::scratch();
            let path = file(&config.dirs);
            let old = path.with_file_name("log.1.jsonl");
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "x".repeat(FULL as usize) + "\n").unwrap();
            std::fs::write(&old, "older\n").unwrap();
            config.hosted = hosted;
            config.log = LogSink::File { path: path.clone() };
            let agent = Service::new(config).attach(ClientKind::Agent, "agent");
            let text = std::fs::read_to_string(&path).unwrap();
            let last: Value = serde_json::from_str(text.lines().last().unwrap()).unwrap();
            assert_eq!(last["message"], "Agent connected: agent");
            assert_eq!(text.lines().count(), if starts { 1 } else { 3 });
            let kept = std::fs::read_to_string(&old).unwrap();
            assert_eq!(kept != "older\n", starts);
            assert_eq!(kept.contains("\"started\""), starts);
            drop(agent);
        }

        let mut config = ServiceConfig::scratch();
        let blocked = folder("log-blocked").join("file");
        std::fs::write(&blocked, "").unwrap();
        config.log = LogSink::File {
            path: blocked.join("log.jsonl"),
        };
        let cx = &Service::new(config);
        assert_eq!(news(cx, &mut 0).len(), 1);
    }

    /// Only the newest entries are held.
    #[test]
    fn a_tail_is_the_newest_entries_asked_for() {
        let cx = &Service::new(ServiceConfig::scratch());
        for n in 0..HELD {
            let name = n.to_string();
            let left = Draft::session(None, SessionWhat::AgentLeft { name });
            cx.log().add(if n % 2 == 0 { left } else { left.warn() });
        }
        let seqs = |asked: Value| -> Vec<u64> {
            let entries = cx.log().tail(&serde_json::from_value(asked).unwrap());
            entries.iter().map(|e| e.seq).collect()
        };
        assert_eq!(seqs(json!({"max": 5000})).len(), HELD);
        assert_eq!(seqs(json!({})).len(), DEFAULT_TAIL);
        assert_eq!(seqs(json!({"since": 999})), [1000, 1001]);
        assert_eq!(seqs(json!({"minLevel": "warn", "max": 2})), [999, 1001]);
        assert!(seqs(json!({"kinds": ["file", "compile"]})).is_empty());
    }

    /// Runs this test again in a process of its own, where it panics.
    #[test]
    fn a_panic_is_in_the_log_file() {
        const LOG: &str = "MALEFICIUM_TEST_CRASH_LOG";
        if let Some(path) = std::env::var_os(LOG) {
            install_panic_hook(path.into());
            panic!("out of paper\nand more");
        }
        let dir = folder("log-crash");
        let path = dir.join("sub/log.jsonl");
        let mut spec = ChildSpec::new(std::env::current_exe().unwrap(), &dir);
        spec.args = vec![
            "log::tests::a_panic_is_in_the_log_file".into(),
            "--exact".into(),
        ];
        spec.env = vec![(LOG.into(), (&path).into())];
        let ended = proc::run(
            &spec,
            Duration::from_secs(60),
            &CancelToken::new(),
            &mut |_, _| {},
        );
        assert!(
            matches!(ended, Ended::Exited(s) if !s.success()),
            "{ended:?}"
        );
        let text = std::fs::read_to_string(&path).unwrap();
        let entry: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(entry["kind"]["what"]["message"], "out of paper");
        let message = entry["message"].as_str().unwrap();
        assert!(message.starts_with("Maleficium crashed: out of paper at log.rs:"));
        assert_eq!(entry["level"], "error");
    }
}
