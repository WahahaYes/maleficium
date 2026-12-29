//! Compile and export jobs against explicit session roots: one slot per main
//! file, whichever roots hold it, runs the one compile sequence on a worker
//! thread, under the outputs flock, and one slot per `(root, dest)` runs bundle
//! exports and browser previews, which take the flock only to read the compiled
//! outputs. A slot runs its jobs in the order they were asked for. Each root has
//! at most one queued there, which its start of the same joins; none joins a
//! running job, which may have read the files already. Jobs are polled or
//! cancelled by id.

use crate::{Actor, Service};
use serde::Serialize;
use ts_rs::TS;
use typed_path::{Utf8UnixPath, Utf8UnixPathBuf};

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::hash::{BuildHasher, RandomState};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use mfw_structure::{
    CompileLine, CompilePhase, CompileStream, Diagnostic, Finding, LineSignal, MissingDependency,
    Severity,
};

use crate::log::{self, CompileWhat, LogEntry, LogKind};
use crate::session::{Bus, JobKind, SessionEvent};
use mfw_papers::bundle::{
    self, ArticleView, BundleExported, BundleWarning, BundleWarningKind, Export, PageFor,
};
use mfw_papers::widgets::{self, Paper};
use mfw_project::engine::{self, Ending};
use mfw_project::export::Refusal;
use mfw_project::outputs::{self, MainOutputs, OutputStamp};
use mfw_project::proc::CancelToken;
use mfw_project::structure::{self, Diagnostics};
use mfw_project::tex::{self, Install, TexFiles, TexInstall};
use mfw_project::{Project, RootId};

/// The longest a [`poll`] waits for a running job to finish.
pub(crate) const MAX_POLL_WAIT_MS: u64 = 60_000;

/// The most diagnostics told of a compile; the rest are counted.
const MAX_DIAGNOSTICS: usize = 100;

/// How many finished jobs a slot keeps of each project: another client's later
/// runs leave the earlier ones to those who still poll them.
const FINISHED_KEPT: usize = 8;

/// How a compile job resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum JobStatus {
    Success,
    Failed,
    TimedOut,
    Cancelled,
}

/// Why a finished compile produced no output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum CompileFailure {
    SpawnFailed,
    EngineError,
    /// The TeX files were not installed.
    TexFiles,
    /// The engine could not get a dependency; the outcome's `missing` says which.
    MissingDependency,
    /// The run was cancelled or superseded before it finished.
    Cancelled,
}

/// How a finished compile ended.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CompileOutcome {
    pub status: JobStatus,
    /// Why there is no pdf; `None` on success.
    pub failure: Option<CompileFailure>,
    /// The failure (or cancel) in a sentence; empty on success.
    pub message: String,
    /// The error line of the engine's output, when that is what `message` holds.
    /// For the log, which keeps no line that may quote the document.
    #[serde(skip)]
    pub error_line: Option<String>,
    /// The dependency the run lacked, when that is why it failed.
    pub missing: Option<MissingDependency>,
    /// The structure and widget diagnostics read after the compile: the first
    /// 100, errors before warnings when there are more.
    pub diagnostics: Vec<Diagnostic>,
    /// How many diagnostics are left out.
    pub truncated: usize,
    /// The pdf's absolute path, on success.
    pub pdf_path: Option<String>,
}

impl CompileOutcome {
    /// A compile that ended with no pdf for `failure`, worded as `message`.
    fn failed(failure: CompileFailure, message: String) -> Self {
        Self::ended(JobStatus::Failed, Some(failure), message)
    }

    fn cancelled() -> Self {
        Self::ended(
            JobStatus::Cancelled,
            Some(CompileFailure::Cancelled),
            String::from("compile cancelled"),
        )
    }

    fn ended(status: JobStatus, failure: Option<CompileFailure>, message: String) -> Self {
        Self {
            status,
            failure,
            message,
            error_line: None,
            missing: None,
            diagnostics: Vec::new(),
            truncated: 0,
            pdf_path: None,
        }
    }
}

/// How a finished export ended.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ExportOutcome {
    pub status: JobStatus,
    /// Why nothing was exported; empty on success.
    pub message: String,
    /// What the export wrote, on success.
    pub exported: Option<BundleExported>,
}

impl ExportOutcome {
    fn of(result: Result<BundleExported, String>, cancelled: bool) -> Self {
        match result {
            Ok(b) => Self {
                status: JobStatus::Success,
                message: String::new(),
                exported: Some(b),
            },
            Err(_) if cancelled => {
                Self::ended(JobStatus::Cancelled, String::from("export cancelled"))
            }
            Err(message) => Self::ended(JobStatus::Failed, message),
        }
    }

    fn ended(status: JobStatus, message: String) -> Self {
        Self {
            status,
            message,
            exported: None,
        }
    }
}

/// How a finished job ended, by its kind.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum JobOutcome {
    Compile(CompileOutcome),
    Export(ExportOutcome),
}

impl JobOutcome {
    pub fn status(&self) -> JobStatus {
        match self {
            JobOutcome::Compile(o) => o.status,
            JobOutcome::Export(o) => o.status,
        }
    }
}

/// What a poll returns: the job's lines and progress so far, and its
/// outcome once it finished.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct JobRecord {
    /// Every line once finished; the last few while running.
    pub lines: Vec<String>,
    pub progress: Progress,
    pub outcome: Option<JobOutcome>,
}

/// A job as every client sees it.
///
/// A [`SessionEvent::Job`] carries the whole of it each time it moves on, to
/// put in the place of what a client held. [`crate::session::SessionInfo`] has
/// the compiles as they are at its `rev`. A client that comes at any time holds
/// them so: it subscribes, asks for `sessionInfo`, takes the compiles there, and
/// then every compile that an event tells of with a higher `rev`, those heard
/// before the answer included. One that ended stays until a later one of the
/// same main file in the same project has ended. A project's compiles go with
/// its [`SessionEvent::ProjectClosed`]: once it is open again, a new `sessionInfo`
/// has them.
///
/// The lines are no part of it. Each comes once, as a [`SessionEvent::JobLine`],
/// and a client has those printed since it subscribed. An event for the progress
/// comes only with a line that tells of a phase, or from the install of the TeX
/// files.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct JobInfo {
    pub id: String,
    pub kind: JobKind,
    /// The main file it compiles or exports (root-relative).
    #[ts(as = "String")]
    pub main: Utf8UnixPathBuf,
    /// Who asked for it.
    pub actor: Actor,
    /// What the prechecks found as it was last asked for; an export has none.
    pub prechecks: Vec<Finding>,
    pub progress: Progress,
    pub state: JobState,
}

/// Where a job is.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum JobState {
    /// Behind another job of the same main file or destination.
    Waiting,
    Running {
        /// When it began, after any install of the TeX files, in milliseconds
        /// since 1970.
        since_ms: u64,
    },
    Ended {
        outcome: JobOutcome,
    },
}

/// How far a job got: the latest phase its lines signalled, or the install of
/// the TeX files before it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    /// `None` until the engine reports a phase.
    pub phase: Option<CompilePhase>,
    /// What the phase is about (a rerun's reason, a tool or file name).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub detail: Option<String>,
    /// TeX passes so far.
    pub pass: u32,
    /// Where the install is, in the phase `tex-files`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub tex_files: Option<TexFiles>,
}

impl Progress {
    /// Fold one line's signal in.
    fn note(&mut self, signal: &LineSignal) {
        self.phase = Some(signal.phase);
        self.detail = signal.detail.clone();
        self.pass += u32::from(signal.phase == CompilePhase::Tex);
    }

    /// The install before the job's own run is at `at`, or over.
    fn install(&mut self, at: Option<TexFiles>) {
        self.phase = at.map(|_| CompilePhase::TexFiles);
        self.tex_files = at;
    }
}

/// What a start answers.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct JobStarted {
    /// The job to poll: a new one, or the queued one it joined.
    pub job: String,
    /// The main file the job compiles or exports (root-relative).
    #[ts(as = "String")]
    pub main_rel: Utf8UnixPathBuf,
    pub joined: bool,
    /// The prechecks' findings, which inform and never block. None does not
    /// mean nothing is missing: packages are checked only once the TeX files
    /// are installed, and a failed check reports nothing. An export has none.
    pub prechecks: Vec<Finding>,
    /// The TeX files are not on this computer: the job installs them first.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub tex_install: Option<TexInstall>,
    /// Files of the project whose unsaved text, in any client, differs from
    /// the disk the job reads.
    #[ts(as = "Vec<String>")]
    pub unsaved: Vec<Utf8UnixPathBuf>,
}

/// A slot: a compile's main file, by its canonical path, or an export's
/// session root and absolute destination.
#[derive(Clone, PartialEq, Eq, Hash)]
enum SlotKey {
    Compile(PathBuf),
    Export(RootId, PathBuf),
}

/// What a job runs.
#[derive(Clone, PartialEq)]
enum Task {
    Compile(MainOutputs),
    Export(Export),
}

impl Task {
    fn kind(&self) -> JobKind {
        match self {
            Task::Compile(_) => JobKind::Compile,
            Task::Export(Export::Bundle(_)) => JobKind::Bundle,
            Task::Export(Export::Page(_)) => JobKind::Preview,
        }
    }

    /// The outcome of a run that ended without a result, `status` and
    /// `why` it ended (`cancelled`, `superseded`, `worker lost`) named
    /// after the job's kind.
    fn ended(&self, status: JobStatus, why: &str) -> JobOutcome {
        let failure = match status {
            JobStatus::Failed => CompileFailure::EngineError,
            _ => CompileFailure::Cancelled,
        };
        match self {
            Task::Compile(_) => JobOutcome::Compile(CompileOutcome::ended(
                status,
                Some(failure),
                format!("compile {why}"),
            )),
            Task::Export(_) => {
                JobOutcome::Export(ExportOutcome::ended(status, format!("export {why}")))
            }
        }
    }
}

/// What was asked for: a job, as the registry and the worker that runs it
/// share it.
#[derive(Clone)]
struct Job {
    id: String,
    slot: SlotKey,
    task: Task,
    /// The session root it was asked for.
    root: RootId,
    /// The main file it compiles or exports (root-relative).
    main: Utf8UnixPathBuf,
    actor: Actor,
    /// What the prechecks of the last start that asked for it found.
    prechecks: Vec<Finding>,
    /// Fired by cancel: the running engine or convert child is killed, and
    /// no later run spawns.
    cancel: CancelToken,
}

impl Job {
    /// What the log's entries of it are about, before it ended.
    fn log_kind(&self) -> LogKind {
        let (job, main) = (Some(self.id.clone()), Some(self.main.clone()));
        match &self.task {
            Task::Compile(_) => {
                let prechecks = self.prechecks.clone();
                let what = CompileWhat::Started { prechecks };
                LogKind::Compile { job, main, what }
            }
            Task::Export(export) => {
                let what = export.into();
                LogKind::Export { job, main, what }
            }
        }
    }

    /// The log's entry of its end. A page that the app makes for itself or its
    /// Article tab has one only when it failed.
    fn ended(&self, outcome: &JobOutcome, secs: f64) -> Option<LogEntry> {
        let own = match self.task {
            Task::Export(Export::Page(PageFor::Compile)) => true,
            Task::Export(Export::Page(PageFor::Reader)) => self.actor == Actor::User,
            _ => false,
        };
        let failed = matches!(outcome.status(), JobStatus::Failed | JobStatus::TimedOut);
        (failed || !own)
            .then(|| LogEntry::ended(self.actor, self.root, self.log_kind(), outcome, secs))
    }
}

/// A job and how far it is.
struct Tracked {
    job: Arc<Job>,
    lines: Vec<String>,
    progress: Progress,
    state: JobState,
}

impl Tracked {
    fn outcome(&self) -> Option<&JobOutcome> {
        match &self.state {
            JobState::Ended { outcome } => Some(outcome),
            JobState::Waiting | JobState::Running { .. } => None,
        }
    }

    /// Every line once finished; the last `tail` while running.
    fn record(&self, tail: usize) -> JobRecord {
        let outcome = self.outcome().cloned();
        let start = match outcome {
            Some(_) => 0,
            None => self.lines.len().saturating_sub(tail.max(1)),
        };
        JobRecord {
            lines: self.lines[start..].to_vec(),
            progress: self.progress.clone(),
            outcome,
        }
    }

    fn info(&self) -> JobInfo {
        let job = &self.job;
        JobInfo {
            id: job.id.clone(),
            kind: job.task.kind(),
            main: job.main.clone(),
            actor: job.actor,
            prechecks: job.prechecks.clone(),
            progress: self.progress.clone(),
            state: self.state.clone(),
        }
    }
}

/// One slot's jobs: the running one, those queued behind it, at most one of
/// each root, and the last [`FINISHED_KEPT`] of each root that finished, oldest
/// first.
#[derive(Default)]
struct Slot {
    running: Option<String>,
    queued: VecDeque<String>,
    finished: Vec<String>,
    /// When the pdf that the last compile that ran left was written, and
    /// whether that compile succeeded.
    left: Option<(SystemTime, bool)>,
}

#[derive(Default)]
struct Registry {
    jobs: HashMap<String, Tracked>,
    slots: HashMap<SlotKey, Slot>,
    /// How many times a job moved on ([`JobInfo`]).
    rev: u64,
}

impl Registry {
    /// Tell the clients where `id` is now.
    fn tell(&mut self, id: &str, bus: &Bus) {
        let Some(tracked) = self.jobs.get(id) else {
            return;
        };
        self.rev += 1;
        bus.publish(&SessionEvent::Job {
            root_id: tracked.job.root,
            rev: self.rev,
            job: tracked.info(),
        });
    }

    /// `id` takes the running place of its slot.
    fn begin(&mut self, id: &str, bus: &Bus) {
        let Some(tracked) = self.jobs.get_mut(id) else {
            return;
        };
        let since_ms = mfw_project::now_ms();
        tracked.state = JobState::Running { since_ms };
        if let Some(slot) = self.slots.get_mut(&tracked.job.slot) {
            slot.running = Some(id.to_owned());
        }
        self.tell(id, bus);
    }

    /// `id` printed `line`.
    fn print(&mut self, id: &str, line: &CompileLine, bus: &Bus) {
        let Some(tracked) = self.jobs.get_mut(id) else {
            return;
        };
        tracked.lines.push(line.text.clone());
        bus.publish(&SessionEvent::JobLine {
            root_id: tracked.job.root,
            job: id.to_owned(),
            text: line.text.clone(),
        });
        if let Some(signal) = &line.signal {
            tracked.progress.note(signal);
            self.tell(id, bus);
        }
    }

    /// The install before the run of `id` is at `at`, or over: then the run
    /// begins.
    fn install(&mut self, id: &str, at: Option<TexFiles>, bus: &Bus) {
        if let Some(tracked) = self.jobs.get_mut(id) {
            tracked.progress.install(at);
            if at.is_none() {
                let since_ms = mfw_project::now_ms();
                tracked.state = JobState::Running { since_ms };
            }
            self.tell(id, bus);
        }
    }

    /// Settle `id` with `outcome`: it leaves its slot's running or queued place
    /// and becomes the slot's last job.
    fn finish(&mut self, id: &str, outcome: JobOutcome, bus: &Bus) {
        let Some(tracked) = self.jobs.get_mut(id) else {
            return;
        };
        tracked.state = JobState::Ended { outcome };
        let job = tracked.job.clone();
        self.tell(id, bus);
        let Some(slot) = self.slots.get_mut(&job.slot) else {
            return;
        };
        slot.running.take_if(|running| running == id);
        slot.queued.retain(|queued| queued != id);
        slot.finished.push(id.to_owned());
        let of_root = |id: &String| self.jobs.get(id).is_some_and(|t| t.job.root == job.root);
        if slot.finished.iter().filter(|id| of_root(id)).count() > FINISHED_KEPT
            && let Some(oldest) = slot.finished.iter().position(of_root)
        {
            self.jobs.remove(&slot.finished.remove(oldest));
        }
    }

    /// Fire `id`'s cancel; a queued job settles at once, as it never ran,
    /// cancelled for `why`. Its entry is the caller's to log, once the
    /// registry is unlocked.
    fn stop(&mut self, id: &str, why: &str, bus: &Bus) -> Option<LogEntry> {
        let job = self.jobs.get(id)?.job.clone();
        job.cancel.cancel();
        if !self.slots.get(&job.slot)?.queued.iter().any(|q| q == id) {
            return None;
        }
        let outcome = job.task.ended(JobStatus::Cancelled, why);
        let entry = job.ended(&outcome, 0.0);
        self.finish(id, outcome, bus);
        entry
    }
}

/// The compiles of every project by main file: those that run or wait, and the
/// last that ended of each. With them the `rev` they are at ([`JobInfo`]).
pub(crate) fn compiles(cx: &Service) -> (u64, Vec<(RootId, JobInfo)>) {
    let reg = cx.jobs().reg();
    let mut told = Vec::new();
    for (key, slot) in &reg.slots {
        if !matches!(key, SlotKey::Compile(_)) {
            continue;
        }
        let tracked = |id: &String| Some((reg.jobs.get(id)?.job.root, reg.jobs.get(id)?));
        // The later of a project takes the place of the one before it.
        let ended: HashMap<_, _> = slot.finished.iter().filter_map(tracked).collect();
        let open = slot.running.iter().chain(&slot.queued).filter_map(tracked);
        told.extend(ended.into_iter().chain(open).map(|(r, t)| (r, t.info())));
    }
    told.sort_by(|(_, a), (_, b)| a.main.cmp(&b.main));
    (reg.rev, told)
}

/// Jobs by id and slot. `settled` wakes polls when a job finishes.
pub(crate) struct Jobs {
    reg: Mutex<Registry>,
    settled: Condvar,
    /// In the id of each of this session's jobs, and of no other session's.
    nonce: String,
    next: AtomicU64,
}

impl Default for Jobs {
    fn default() -> Self {
        Self {
            reg: Default::default(),
            settled: Default::default(),
            nonce: format!("{:08x}", RandomState::new().hash_one(0) >> 32),
            next: Default::default(),
        }
    }
}

impl Jobs {
    /// The registry, locked.
    fn reg(&self) -> MutexGuard<'_, Registry> {
        mfw_project::lock(&self.reg)
    }

    /// Whether no job runs or waits to.
    pub(crate) fn is_idle(&self) -> bool {
        self.reg().jobs.values().all(|t| t.outcome().is_some())
    }

    fn next_id(&self) -> String {
        let n = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        format!("job-{}-{n}", self.nonce)
    }

    /// Why there is no job `id`: it is another session's, or nobody's.
    fn unknown(&self, id: &str) -> String {
        let numbered = id.strip_prefix("job-").and_then(|id| id.split_once('-'));
        match numbered {
            Some((nonce, _)) if nonce != self.nonce => {
                "this job is from another Maleficium session, or from before a restart: \
                 if you still need it, start it again here"
                    .to_owned()
            }
            _ => format!("no such job: {id}"),
        }
    }
}

/// A status line of the compile's own (not the engine's).
fn status(text: String) -> CompileLine {
    CompileLine {
        stream: CompileStream::Status,
        text,
        signal: None,
    }
}

/// A cancelled compile: it keeps none of its lines.
fn cancelled_compile() -> engine::Compiled {
    engine::Compiled {
        status: Ending::Cancelled,
        lines: Vec::new(),
        missing: None,
    }
}

/// The outcome of the engine's run, before diagnostics: the pdf on success,
/// otherwise why there is none.
fn outcome_of(out: &MainOutputs, compiled: Result<&engine::Compiled, String>) -> CompileOutcome {
    let c = match compiled {
        Ok(c) => c,
        Err(message) => return CompileOutcome::failed(CompileFailure::SpawnFailed, message),
    };
    let mut error_line = None;
    let (failure, message) = match c.status {
        Ending::Success => (None, String::new()),
        Ending::Failed => match &c.missing {
            Some(missing) => (Some(CompileFailure::MissingDependency), missing.text()),
            None => {
                error_line = Some(c.error_line().to_owned());
                (Some(CompileFailure::EngineError), c.failure_text())
            }
        },
        Ending::TimedOut => (
            Some(CompileFailure::EngineError),
            format!(
                "compile timed out after {}s (engine produced no exit — killed)",
                engine::TIMEOUT.as_secs()
            ),
        ),
        Ending::Cancelled => (
            Some(CompileFailure::Cancelled),
            String::from("compile cancelled"),
        ),
    };
    CompileOutcome {
        status: match c.status {
            Ending::Success => JobStatus::Success,
            Ending::Failed => JobStatus::Failed,
            Ending::TimedOut => JobStatus::TimedOut,
            Ending::Cancelled => JobStatus::Cancelled,
        },
        failure,
        message,
        error_line,
        missing: c.missing.clone(),
        diagnostics: Vec::new(),
        truncated: 0,
        pdf_path: (c.status == Ending::Success).then(|| {
            out.outdir
                .join(&out.pdf_name)
                .to_string_lossy()
                .into_owned()
        }),
    }
}

/// The engine's run, which writes into the emptied folder of `staged`.
fn run_engine(
    cx: &Service,
    staged: &MainOutputs,
    cancel: &CancelToken,
    on_line: &mut dyn FnMut(&CompileLine),
) -> Result<engine::Compiled, String> {
    outputs::unstage(staged)?;
    engine::compile(staged, cx.dirs(), cx.engine(), cancel, on_line)
}

/// Makes what a run left in `staged` the outputs in `out`, or keeps those there
/// when it did not end well (`whole`). A paper's sidecar that does not read ends
/// with the run either way.
fn keep(staged: &MainOutputs, out: &MainOutputs, whole: bool) -> Result<(), String> {
    // A good run that wrote no sidecar: the document does not load the
    // package, so the paper has no widgets.
    let bare = whole && !widgets::sidecar_file(staged).is_file();
    outputs::place(staged, out, whole)?;
    if bare || (!whole && widgets::recorded(out).is_err()) {
        outputs::clear(&widgets::sidecar_file(out))?;
    }
    Ok(())
}

/// The one compile sequence: the engine, its log and outputs kept, and
/// diagnostics after every compile.
fn sequence(
    cx: &Service,
    p: &Project,
    main_rel: &Utf8UnixPath,
    out: &MainOutputs,
    cancel: &CancelToken,
    on_line: &mut dyn FnMut(&CompileLine),
) -> CompileOutcome {
    let staged = out.staged();
    let mut compiled = run_engine(cx, &staged, cancel, on_line);
    if cancel.is_cancelled() {
        compiled = Ok(cancelled_compile());
    }
    if let Ok(c) = &compiled
        && let Err(e) = outputs::write_engine_log(out, &c.texts())
    {
        cx.problem(Some(p.id()), e);
    }
    let mut outcome = outcome_of(out, compiled.as_ref().map_err(String::clone));
    let whole = outcome.status == JobStatus::Success;
    match keep(&staged, out, whole) {
        Err(e) if whole => outcome = CompileOutcome::failed(CompileFailure::EngineError, e),
        Err(e) => cx.problem(
            Some(p.id()),
            format!("the run of {main_rel} was not cleared: {e}"),
        ),
        Ok(()) => {}
    }
    match diagnostics(cx, p, main_rel) {
        Ok(d) => (outcome.diagnostics, outcome.truncated) = (d.diagnostics, d.truncated),
        Err(e) => on_line(&status(format!("diagnostics: {e}"))),
    }
    outcome
}

/// What the last compile reported ([`structure::diagnostics`]) and, once it
/// has left a PDF, what there is to say about the compiled paper's widgets:
/// the first [`MAX_DIAGNOSTICS`], errors before warnings when there are more, and
/// the rest counted in `truncated`. A paper that does not
/// read ([`widgets::read`]) is one error, on the main file's first line.
pub(crate) fn diagnostics(
    cx: &Service,
    p: &Project,
    main_rel: &Utf8UnixPath,
) -> Result<Diagnostics, String> {
    let mut d = structure::diagnostics(p, main_rel, &cx.engine().tex)?;
    let o = outputs::outputs_of(p, main_rel)?;
    if d.compiled && o.outdir.join(&o.pdf_name).is_file() {
        match widgets::read(p, main_rel) {
            Ok(paper) => {
                let placed = of_widgets(p, &paper, &o, &d.main);
                d.diagnostics.extend(placed);
            }
            Err(message) => d.diagnostics.push(Diagnostic {
                path: Some(d.main.clone()),
                line: 1,
                message,
                severity: Severity::Error,
                external: false,
            }),
        }
    }
    d.truncated = d.diagnostics.len().saturating_sub(MAX_DIAGNOSTICS);
    if d.truncated > 0 {
        d.diagnostics.sort_by_key(|d| d.severity != Severity::Error);
        d.diagnostics.truncate(MAX_DIAGNOSTICS);
    }
    Ok(d)
}

/// The compiled paper's widget diagnostics as diagnostics of their widgets'
/// source: the line where the widget's macro ends, in the file the widget
/// list records. One without a position goes on the main file's first line.
fn of_widgets(
    p: &Project,
    paper: &Paper,
    o: &MainOutputs,
    main: &Utf8UnixPathBuf,
) -> Vec<Diagnostic> {
    let at = |id: &str| {
        let at = paper.widgets.iter().find(|w| w.id == id)?.at.as_ref()?;
        let path = match &at.file {
            None => main.clone(),
            Some(f) => mfw_project::fs::rel_to(p.root(), &o.dir.join(f.as_str())).ok()?,
        };
        Some((path, at.line))
    };
    mfw_papers::diagnostics::of(p, paper)
        .into_iter()
        .map(|w| {
            let (path, line) = at(&w.widget).unwrap_or_else(|| (main.clone(), 1));
            Diagnostic {
                path: Some(path),
                line,
                message: w.message,
                severity: w.severity,
                external: false,
            }
        })
        .collect()
}

impl Service {
    /// Fire the exit token (conversions outside jobs stop), cancel every
    /// unfinished job and give the workers a second to kill their children:
    /// the process exit hook calls this. Only jobs are waited for: the converter
    /// of a document structure whose thread has not yet seen the token ends with
    /// this process.
    pub fn shutdown(&self) {
        self.exit_token().cancel();
        let jobs = self.jobs();
        let mut reg = jobs.reg();
        let open: Vec<String> = reg
            .jobs
            .iter()
            .filter(|(_, t)| t.outcome().is_none())
            .map(|(id, _)| id.clone())
            .collect();
        let stopped = open.iter().map(|id| reg.stop(id, "cancelled", self.bus()));
        let stopped: Vec<_> = stopped.collect();
        let until = Instant::now() + Duration::from_secs(1);
        while open
            .iter()
            .any(|id| reg.jobs.get(id).is_some_and(|t| t.outcome().is_none()))
        {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            reg = jobs
                .settled
                .wait_timeout(reg, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        drop(reg);
        for entry in stopped.into_iter().flatten() {
            self.log().add(entry);
        }
    }
}

/// Start compiling `rel` of `root_id` on behalf of `actor`: joins the run
/// `root_id` has queued on the file's slot, else queues one behind those of
/// every project there, else starts one on a worker thread. Runs the prechecks
/// first (a failed one reports nothing). Refused once Maleficium or its engine
/// was replaced.
pub(crate) fn start(
    cx: &Service,
    root_id: RootId,
    rel: &Utf8UnixPath,
    actor: Actor,
) -> Result<JobStarted, String> {
    if cx.stale().is_some() {
        return Err(mfw_project::proc::UPDATED.to_owned());
    }
    let p = &cx.project(root_id)?;
    let abs = mfw_project::fs::resolve_in(p, rel.as_str())?;
    if !abs.is_file() {
        return Err(format!("not a file: {rel}"));
    }
    let main = mfw_project::fs::rel_to(p.root(), &abs)?;
    let out = outputs::main_outputs(cx.dirs().cache(), &abs)?;
    let prechecks = structure::precompile_checks(p, &main, &cx.engine().tex).unwrap_or_default();
    let new = Job {
        id: cx.jobs().next_id(),
        slot: SlotKey::Compile(out.main()),
        task: Task::Compile(out),
        root: root_id,
        main: main.clone(),
        actor,
        prechecks: prechecks.clone(),
        cancel: CancelToken::new(),
    };
    let (job, joined) = enqueue(cx, new)?;
    Ok(JobStarted {
        job,
        main_rel: main,
        joined,
        prechecks,
        tex_install: tex::to_install(&cx.engine().tex),
        unsaved: mfw_project::unsaved::files(p),
    })
}

/// Start exporting `main_rel` of `root_id` as `export` on behalf of
/// `actor`: joins the run queued on its destination's slot when it is the
/// same export of the same main, or a page's, else queues one behind the
/// running export (superseding another queued one), else starts one on a worker
/// thread. The page of a compile that just ended stops one still being made for
/// an earlier compile, unless someone asked for that one.
pub(crate) fn start_export(
    cx: &Service,
    root_id: RootId,
    main_rel: &Utf8UnixPath,
    export: Export,
    actor: Actor,
) -> Result<JobStarted, Refusal> {
    let p = &cx.project(root_id)?;
    let new = Job {
        id: cx.jobs().next_id(),
        slot: SlotKey::Export(root_id, export.dest(p, main_rel)?),
        task: Task::Export(export),
        root: root_id,
        main: main_rel.to_owned(),
        actor,
        prechecks: Vec::new(),
        cancel: CancelToken::new(),
    };
    let (job, joined) = enqueue(cx, new)?;
    Ok(JobStarted {
        job,
        main_rel: main_rel.to_owned(),
        joined,
        prechecks: Vec::new(),
        tex_install: tex::to_install(&cx.engine().tex),
        unsaved: mfw_project::unsaved::files(p),
    })
}

/// Put `new` in its slot: join the job its root has queued there when that runs
/// the same task of the same main (one of another is superseded), which then has
/// the findings of `new`, else queue
/// `new` last behind the running one, else start it on a worker. Returns the job
/// and whether it was joined. Fails, with the slot as it was, once the session
/// shuts down or when no worker can start.
fn enqueue(cx: &Service, new: Job) -> Result<(String, bool), String> {
    let new = Arc::new(new);
    let mut reg = cx.jobs().reg();
    // Under the registry's lock: a job is refused here, or `shutdown` finds it.
    if cx.exit_token().is_cancelled() {
        return Err("Maleficium is closing".to_owned());
    }
    let for_compile = Task::Export(Export::Page(PageFor::Compile));
    let running = reg.slots.get(&new.slot).and_then(|s| s.running.as_ref());
    if new.task == for_compile
        && let Some(running) = running.and_then(|id| reg.jobs.get(id))
        && running.job.task == for_compile
    {
        running.job.cancel.cancel();
    }
    let queued = reg.slots.get(&new.slot).into_iter().flat_map(|s| &s.queued);
    let mut queued = queued.filter_map(|q| Some(&reg.jobs.get(q)?.job));
    let own = queued.find(|job| job.root == new.root).cloned();
    let mut superseded = None;
    if let Some(job) = &own
        && let (Task::Export(Export::Page(there)), Task::Export(Export::Page(whom))) =
            (&job.task, &new.task)
    {
        if whom > there
            && let Some(tracked) = reg.jobs.get_mut(&job.id)
        {
            let queued = Arc::make_mut(&mut tracked.job);
            (queued.task, queued.actor) = (new.task.clone(), new.actor);
        }
        return Ok((job.id.clone(), true));
    }
    if let Some(job) = own {
        if job.task == new.task && job.main == new.main {
            if job.prechecks != new.prechecks
                && let Some(tracked) = reg.jobs.get_mut(&job.id)
            {
                Arc::make_mut(&mut tracked.job).prechecks = new.prechecks.clone();
                reg.tell(&job.id, cx.bus());
            }
            return Ok((job.id.clone(), true));
        }
        superseded = reg.stop(&job.id, "superseded", cx.bus());
        cx.jobs().settled.notify_all();
    }
    let id = new.id.clone();
    let slot = reg.slots.entry(new.slot.clone()).or_default();
    let runs = slot.running.is_none();
    if runs {
        let (cx, first) = (cx.clone(), new.clone());
        std::thread::Builder::new()
            .spawn(move || work(&cx, first))
            .map_err(|e| format!("could not start a thread for {}: {e}", new.main))?;
    } else {
        slot.queued.push_back(id.clone());
    }
    let tracked = Tracked {
        job: new,
        lines: Vec::new(),
        progress: Progress::default(),
        state: JobState::Waiting,
    };
    reg.jobs.insert(id.clone(), tracked);
    if runs {
        reg.begin(&id, cx.bus());
    } else {
        reg.tell(&id, cx.bus());
    }
    drop(reg);
    if let Some(entry) = superseded {
        cx.log().add(entry);
    }
    Ok((id, false))
}

/// Run one job to its outcome, streaming its lines to `on_line`. It installs
/// the TeX files first when they are not there, and then sets `began` anew.
fn run_task(
    cx: &Service,
    job: &Job,
    began: &mut Instant,
    on_line: &mut dyn FnMut(&CompileLine),
) -> JobOutcome {
    let Job {
        cancel,
        task,
        main,
        root,
        ..
    } = job;
    // Held to the end, though the session may close the project meanwhile.
    let p = cx.project(*root);
    let mut logged = log::install(cx, job.actor, *root, cancel);
    let on_install = &mut |install: Install<'_>| {
        logged(&install);
        let at = match install {
            Install::At(at) => Some(at),
            Install::Ended(_) => {
                *began = Instant::now();
                None
            }
        };
        cx.jobs().reg().install(&job.id, at, cx.bus());
    };
    match task {
        Task::Compile(out) => JobOutcome::Compile(match p {
            Ok(p) => match tex::ensure(cx.engine(), cancel, on_install) {
                Ok(_in_use) => {
                    let outcome = locked(cx, &p, main, out, cancel, on_line);
                    if outcome.status == JobStatus::Success {
                        make_pages(cx, out, job.actor);
                    }
                    outcome
                }
                Err(_) if cancel.is_cancelled() => CompileOutcome::cancelled(),
                Err(e) => CompileOutcome::failed(CompileFailure::TexFiles, e),
            },
            Err(e) => CompileOutcome::failed(CompileFailure::SpawnFailed, e),
        }),
        Task::Export(export) => {
            let r = p.and_then(|p| {
                let main = &structure::main_of(&p, main)?;
                let (mut b, written) = export.run(&p, cx.engine(), main, cancel, on_install)?;
                if outdated(cx, &p, main, written) {
                    let kind = BundleWarningKind::EarlierCompile;
                    let text = match export {
                        Export::Bundle(_) => "the text is from the source as it is now, and the rest may not match it",
                        Export::Page(_) => "the page may not match the source as it is now",
                    };
                    let message = format!("the compiled PDF behind this page is older than the last compile of {main}: {text}");
                    b.warnings.insert(0, BundleWarning { kind, message });
                }
                Ok(b)
            });
            JobOutcome::Export(ExportOutcome::of(r, cancel.is_cancelled()))
        }
    }
}

/// Start making the page of the main file of `out` in every open project that
/// holds it, as `actor`'s compile left a new PDF. Only the app's own session
/// does, not a private one.
fn make_pages(cx: &Service, out: &MainOutputs, actor: Actor) {
    if cx.private().is_some() {
        return;
    }
    let open: Vec<_> = cx.projects().values().map(|o| o.project.clone()).collect();
    for p in open {
        let Ok(main) = mfw_project::fs::rel_to(p.root(), &out.main()) else {
            continue;
        };
        let page = Export::Page(PageFor::Compile);
        let started = start_export(cx, p.id(), &main, page, actor);
        if let Err(e) = started.map_err(String::from)
            && !cx.exit_token().is_cancelled()
        {
            let what = format!("the page of {main} was not made: {e}");
            cx.problem(Some(p.id()), what);
        }
    }
}

/// A slot's worker: runs `first`, then each job queued behind it, until
/// the queue is empty. A job's end is in the log before anyone hears of it.
fn work(cx: &Service, first: Arc<Job>) {
    let mut next = Some(first);
    while let Some(job) = next {
        let mut on_line = |l: &CompileLine| cx.jobs().reg().print(&job.id, l, cx.bus());
        if job.task.kind() == JobKind::Compile {
            cx.log()
                .add(LogEntry::new(job.actor, Some(job.root), job.log_kind()));
        }
        let mut began = Instant::now();
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run_task(cx, &job, &mut began, &mut on_line)
        }))
        .unwrap_or_else(|_| job.task.ended(JobStatus::Failed, "worker lost"));
        if let Some(entry) = job.ended(&outcome, began.elapsed().as_secs_f64()) {
            cx.log().add(entry);
        }
        let mut reg = cx.jobs().reg();
        reg.finish(&job.id, outcome, cx.bus());
        let slot = reg.slots.get_mut(&job.slot);
        next = slot.and_then(|s| s.queued.pop_front()).and_then(|id| {
            reg.begin(&id, cx.bus());
            Some(reg.jobs.get(&id)?.job.clone())
        });
        cx.jobs().settled.notify_all();
    }
}

/// The compile sequence under the outputs flock of the main file. Waiting
/// for it is cancellable.
fn locked(
    cx: &Service,
    p: &Project,
    main: &Utf8UnixPath,
    out: &MainOutputs,
    cancel: &CancelToken,
    on_line: &mut dyn FnMut(&CompileLine),
) -> CompileOutcome {
    let wait = &mut || {
        on_line(&status(format!(
            "waiting for another compile of {main} to finish"
        )));
    };
    // The lock goes with `_lock` when this returns.
    let _lock = match outputs::lock(out, cancel, wait) {
        Ok(Some(f)) => f,
        Ok(None) => return CompileOutcome::cancelled(),
        Err(e) => return CompileOutcome::failed(CompileFailure::SpawnFailed, e),
    };
    let outcome = sequence(cx, p, main, out, cancel, on_line);
    let pdf = out.outdir.join(&out.pdf_name);
    if let Ok(written) = std::fs::metadata(&pdf).and_then(|m| m.modified()) {
        let left = (written, outcome.status == JobStatus::Success);
        let key = SlotKey::Compile(out.main());
        cx.jobs().reg().slots.entry(key).or_default().left = Some(left);
    }
    crate::session::output_changed(cx, out);
    outcome
}

/// Remove the outputs of `main_rel`, which go with those of every main file in
/// its folder, and tell the clients of each one whose pdf a compile here left.
/// How many files went. Refused while one of them compiles.
pub(crate) fn clean(
    cx: &Service,
    root_id: RootId,
    main_rel: &Utf8UnixPath,
) -> Result<usize, String> {
    let p = &cx.project(root_id)?;
    let main = structure::main_of(p, main_rel)?;
    let out = outputs::outputs_of(p, &main)?;
    // Held until the clients are told: no compile leaves a pdf in between.
    let _locks = outputs::lock_beside(&out)?;
    let removed = outputs::clean_outputs(&out)?;
    let mut mains = BTreeSet::from([out.main()]);
    let beside = |(key, slot): (&SlotKey, &Slot)| match key {
        SlotKey::Compile(m) if m.parent() == Some(&out.dir) => slot.left.map(|_| m.clone()),
        _ => None,
    };
    mains.extend(cx.jobs().reg().slots.iter().filter_map(beside));
    for main in mains {
        let out = outputs::main_outputs(cx.dirs().cache(), &main)?;
        crate::session::output_changed(cx, &out);
    }
    Ok(removed)
}

/// A job's record, waiting up to `wait_ms` (at most [`MAX_POLL_WAIT_MS`])
/// for it to finish: every line once finished, the last `tail` while
/// running.
pub(crate) fn poll(
    cx: &Service,
    job: &str,
    wait_ms: u64,
    tail: usize,
) -> Result<JobRecord, String> {
    let jobs = cx.jobs();
    let until = Instant::now() + Duration::from_millis(wait_ms.min(MAX_POLL_WAIT_MS));
    let mut reg = jobs.reg();
    loop {
        let tracked = reg.jobs.get(job).ok_or_else(|| jobs.unknown(job))?;
        let left = until.saturating_duration_since(Instant::now());
        if tracked.outcome().is_some() || left.is_zero() {
            return Ok(tracked.record(tail));
        }
        reg = jobs
            .settled
            .wait_timeout(reg, left)
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
}

/// Whether the pdf an export read, last written at `written`, is older than
/// this session's last compile of `main` (canonical) that ran, from whichever
/// project: that compile left a newer one, or left this one and did not succeed.
pub(crate) fn outdated(
    cx: &Service,
    p: &Project,
    main: &Utf8UnixPath,
    written: Option<SystemTime>,
) -> bool {
    let key = SlotKey::Compile(p.root().join(main.as_str()));
    let left = cx.jobs().reg().slots.get(&key).and_then(|s| s.left);
    left.zip(written)
        .is_some_and(|((left, succeeded), written)| {
            written < left || (written == left && !succeeded)
        })
}

/// The page of `main_rel`'s last compile for the app's Article tab, once it is
/// made.
pub(crate) fn article(
    cx: &Service,
    root_id: RootId,
    main_rel: &Utf8UnixPath,
    actor: Actor,
) -> Result<ArticleView, String> {
    let page = Export::Page(PageFor::Reader);
    let job = start_export(cx, root_id, main_rel, page, actor)?.job;
    loop {
        match poll(cx, &job, MAX_POLL_WAIT_MS, 0)?.outcome {
            None => {}
            Some(JobOutcome::Export(ended)) => {
                return bundle::article_view(&ended.exported.ok_or(ended.message)?);
            }
            Some(JobOutcome::Compile(_)) => return Err(format!("{job} made no page")),
        }
    }
}

/// Cancel a job, for every caller polling it: the worker kills the
/// running engine or converter and spawns nothing after. A settled job has
/// "nothing to cancel".
pub(crate) fn cancel(cx: &Service, job: &str) -> Result<(), String> {
    let jobs = cx.jobs();
    let mut reg = jobs.reg();
    let found = reg.jobs.get(job).ok_or_else(|| jobs.unknown(job))?;
    if found.outcome().is_some() {
        return Err(String::from("nothing to cancel"));
    }
    let stopped = reg.stop(job, "cancelled", cx.bus());
    drop(reg);
    jobs.settled.notify_all();
    if let Some(entry) = stopped {
        cx.log().add(entry);
    }
    Ok(())
}

/// How a compile ended.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LastCompile {
    pub status: JobStatus,
    /// Why it left no pdf; `None` on success.
    pub failure: Option<CompileFailure>,
    /// The failure (or cancel) in a sentence; empty on success.
    pub message: String,
}

/// How the last compile of the main file of `o` to finish ended.
fn last_compile(cx: &Service, o: &MainOutputs) -> Option<LastCompile> {
    let reg = cx.jobs().reg();
    let id = reg
        .slots
        .get(&SlotKey::Compile(o.main()))?
        .finished
        .last()?;
    match reg.jobs.get(id)?.outcome()? {
        JobOutcome::Compile(ended) => Some(LastCompile {
            status: ended.status,
            failure: ended.failure,
            message: ended.message.clone(),
        }),
        JobOutcome::Export(_) => None,
    }
}

/// What the last compile of one main file left.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OutputInfo {
    /// `None` when no compile has left a pdf.
    pub stamp: Option<OutputStamp>,
    pub diagnostics: Diagnostics,
    /// How this session's last compile ended, from whichever project.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last: Option<LastCompile>,
    /// The end of the engine log, when asked for and there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub log: Option<String>,
}

/// The outputs of `main_rel`, with the last `log_lines` lines of its engine
/// log. Before any compile there is nothing but `diagnostics` that say so.
pub(crate) fn output_info(
    cx: &Service,
    root_id: RootId,
    main_rel: &Utf8UnixPath,
    log_lines: Option<usize>,
) -> Result<OutputInfo, String> {
    let p = &cx.project(root_id)?;
    let o = outputs::outputs_of(p, main_rel)?;
    let stamp = outputs::output_stamp(&o)?;
    let last = last_compile(cx, &o);
    Ok(OutputInfo {
        stamp,
        diagnostics: diagnostics(cx, p, main_rel)?,
        last,
        log: log_lines
            .filter(|_| outputs::log_file(&o.outdir, &o.main_file).is_file())
            .map(|n| outputs::log_tail(p, main_rel, n))
            .transpose()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{ExportAnswer, ExportPdfParams, Request, Response};
    use crate::{Attached, ClientKind, ServiceConfig};
    use mfw_papers::bundle::{BundleDest, BundleProfile};

    impl JobRecord {
        /// The outcome's status; none while it runs.
        fn status(&self) -> Option<JobStatus> {
            self.outcome.as_ref().map(JobOutcome::status)
        }

        /// The finished compile's outcome.
        fn compiled(self) -> CompileOutcome {
            match self.outcome {
                Some(JobOutcome::Compile(o)) => o,
                other => panic!("not a finished compile: {other:?}"),
            }
        }
    }

    #[test]
    fn progress_follows_the_phase_and_counts_passes() {
        let mut p = Progress::default();
        for (line, phase, detail, pass) in [
            ("note: Running TeX ...", CompilePhase::Tex, None, 1),
            ("plain text with no signal", CompilePhase::Tex, None, 1),
            (
                "note: Running BibTeX on main.aux ...",
                CompilePhase::Bibliography,
                Some("bibtex"),
                1,
            ),
            ("note: Running TeX ...", CompilePhase::Tex, None, 2),
        ] {
            if let Some(signal) = mfw_structure::line_signal(line) {
                p.note(&signal);
            }
            let at = (p.phase, p.detail.as_deref(), p.pass);
            assert_eq!(at, (Some(phase), detail, pass), "{line}");
        }
    }

    #[test]
    fn start_rejects_outside_root() {
        let cx = &Service::new(ServiceConfig::scratch());
        let dir = crate::testing::folder("job");
        let id = cx.open(&dir.to_string_lossy()).unwrap().id();
        let unknown = "0".repeat(32).parse().unwrap();
        assert!(start(cx, unknown, Utf8UnixPath::new("main.tex"), Actor::User).is_err());
        for bad in mfw_project::test_scratch::escapes() {
            assert!(
                start(cx, id, Utf8UnixPath::new(bad), Actor::User).is_err(),
                "{bad}"
            );
        }
    }

    fn outputs_at(dir: &std::path::Path) -> MainOutputs {
        MainOutputs {
            dir: dir.to_path_buf(),
            main_file: String::from("main.tex"),
            outdir: dir.join("out"),
            pdf_name: String::from("main.pdf"),
        }
    }

    fn compiled(status: Ending) -> engine::Compiled {
        engine::Compiled {
            status,
            lines: Vec::new(),
            missing: None,
        }
    }

    #[test]
    fn an_outcome_carries_the_pdf_path_or_says_why_there_is_none() {
        let o = outputs_at(std::path::Path::new("/tmp/paper"));
        let r = outcome_of(&o, Ok(&compiled(Ending::Success)));
        let pdf = std::path::Path::new("/tmp/paper")
            .join("out")
            .join("main.pdf");
        assert_eq!(r.pdf_path, Some(pdf.to_string_lossy().into_owned()));
        assert!(r.failure.is_none() && r.message.is_empty());
        let r = outcome_of(&o, Ok(&compiled(Ending::TimedOut)));
        assert!(r.pdf_path.is_none());
        assert_eq!(r.failure, Some(CompileFailure::EngineError));
        assert!(r.message.contains("after 120s"));
        let r = outcome_of(&o, Ok(&compiled(Ending::Cancelled)));
        assert_eq!(
            (r.status, r.failure),
            (JobStatus::Cancelled, Some(CompileFailure::Cancelled))
        );
        assert_eq!(r.message, "compile cancelled");
        let r = outcome_of(&o, Err(String::from("no engine")));
        assert_eq!(r.failure, Some(CompileFailure::SpawnFailed));
        assert_eq!(r.message, "no engine");
    }

    #[test]
    fn a_job_the_session_does_not_have_says_why() {
        let [other, cx] = &[(); 2].map(|()| Service::new(ServiceConfig::scratch()));
        let elsewhere = "this job is from another Maleficium session";
        for (id, why) in [
            (other.jobs().next_id(), elsewhere),
            (cx.jobs().next_id(), "no such job"),
            ("job-404".to_owned(), "no such job"),
        ] {
            let polled = poll(cx, &id, 0, 10).unwrap_err();
            assert!(polled.starts_with(why), "{id}: {polled}");
            assert_eq!(cancel(cx, &id), Err(polled));
        }
    }

    #[test]
    fn a_session_that_shut_down_starts_no_job() {
        let cx = &Service::new(ServiceConfig::scratch());
        let id = scripted(cx, "closing", r#"{"compile": []}"#);
        cx.shutdown();
        let refused = start(cx, id, Utf8UnixPath::new("main.tex"), Actor::User);
        assert_eq!(refused.unwrap_err(), "Maleficium is closing");
    }

    /// How many times the fake engine ran `sub`.
    fn runs(root: &std::path::Path, sub: &str) -> usize {
        std::fs::read_to_string(root.join(format!("fake-engine.count-{sub}")))
            .map_or(0, |n| n.trim().parse().unwrap_or(0))
    }

    /// Polls `job` until `done` holds for its record or it finishes (30 s
    /// at most), returning that record.
    fn poll_until(cx: &Service, job: &str, done: impl Fn(&JobRecord) -> bool) -> JobRecord {
        let t0 = std::time::Instant::now();
        let mut rec = poll(cx, job, 0, 50).unwrap();
        while !done(&rec) && rec.outcome.is_none() {
            assert!(t0.elapsed().as_secs() < 30, "it never came: {rec:?}");
            rec = poll(cx, job, 20, 50).unwrap();
        }
        rec
    }

    /// Starts a compile of `main.tex` of `id`.
    fn run(cx: &Service, id: RootId) -> JobStarted {
        start(cx, id, Utf8UnixPath::new("main.tex"), Actor::User).unwrap()
    }

    /// Compiles `main.tex` of `id` to the end.
    fn compile(cx: &Service, id: RootId) -> JobRecord {
        poll(cx, &run(cx, id).job, 30_000, 50).unwrap()
    }

    /// A project of one main file whose engine runs play `script`.
    fn scripted(cx: &Service, name: &str, script: &str) -> RootId {
        let dir = crate::testing::folder(&format!("scripted-{name}"));
        std::fs::write(dir.join("main.tex"), "x").unwrap();
        std::fs::write(dir.join("fake-engine.jsonl"), script).unwrap();
        cx.open(&dir.to_string_lossy()).unwrap().id()
    }

    /// A paper that does not read, an older package's among them, gets one
    /// error, on its main file. The next engine run clears it, whether that
    /// run fails or the paper no longer loads the package. A paper that reads
    /// outlives a failed run, and a good run without the package empties it.
    #[test]
    fn a_paper_that_does_not_read_is_one_error_until_the_next_run() {
        let cx = &Service::new(ServiceConfig::scratch());
        let leaves = |record: &str| {
            serde_json::json!({"compile": [
                {"write": {"path": "{outdir}/main.pdf", "text": "%PDF"}},
                {"write": {"path": "{outdir}/main.mfw", "text": record}},
            ]})
            .to_string()
        };
        let old = leaves("mfw 1\nwidget|a|custom|html:w/a\nwidget|b|custom|html:w/b\n");
        let bad = "mfw 2\nreader|measure|huge\n";
        let misread = leaves(bad);
        let current = leaves("mfw 2\nmeta|language|en\n");
        let fails = r#"{"compile": [{"err": "error: main.tex:3: Undefined control sequence"}, {"exit": 1}]}"#;
        let bare = r#"{"compile": []}"#;
        let runs = [&old, fails, &misread, bare, &current, fails, bare];
        let id = scripted(cx, "misread", &runs.join("\n"));
        let error = |line: u32, message: &str| mfw_structure::Diagnostic {
            path: Some("main.tex".into()),
            line,
            message: message.into(),
            severity: mfw_structure::Severity::Error,
            external: false,
        };
        let failed = [error(3, "Undefined control sequence")];
        let told = [error(1, &Paper::parse("mfw 1\n").unwrap_err())];
        let why = [error(1, &Paper::parse(bad).unwrap_err())];
        for (n, (want, language)) in [
            (&told[..], None),
            (&failed, None),
            (&why, None),
            (&[], None),
            (&[], Some("en")),
            (&failed, Some("en")),
            (&[], None),
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(compile(cx, id).compiled().diagnostics, want, "run {n}");
            let paper = widgets::read(&cx.project(id).unwrap(), Utf8UnixPath::new("main.tex")).ok();
            let kept = paper.and_then(|p| p.meta.language);
            assert_eq!(kept.as_deref(), language, "run {n}");
        }
    }

    /// A pdf that cannot be put in place fails the compile, which says so: a
    /// folder in its place is refused as Windows refuses a pdf that a program
    /// has open.
    #[test]
    fn a_pdf_that_cannot_be_replaced_fails_the_compile() {
        let cx = &Service::new(ServiceConfig::scratch());
        let script = r#"{"compile": [{"write": {"path": "{outdir}/main.pdf", "text": "%PDF"}}]}"#;
        let id = scripted(cx, "held-pdf", script);
        let o = outputs::outputs_of(&cx.project(id).unwrap(), Utf8UnixPath::new("main.tex"));
        std::fs::create_dir_all(o.unwrap().outdir.join("main.pdf")).unwrap();
        let ended = compile(cx, id).compiled();
        assert_eq!(ended.status, JobStatus::Failed);
        assert_eq!(ended.failure, Some(CompileFailure::EngineError));
        assert!(ended.message.starts_with("cannot replace"), "{ended:?}");
    }

    /// A widget's diagnostic is on the line its macro ends on, in the file it
    /// is in; without a position, on the main file's first line.
    #[test]
    fn a_widgets_diagnostic_is_on_its_line() {
        let cx = &Service::new(ServiceConfig::scratch());
        let mut record = String::from("mfw 2\n");
        for (id, at) in [
            ("one", "at|one|11|\n"),
            ("two", "at|two|7|sections/two.tex\n"),
            ("three", ""),
        ] {
            record.push_str(&format!(
                "widget|{id}|nowhere|||a.png|height=1pt|A\nsize|{id}|80pt|60pt|345pt\n{at}"
            ));
        }
        let script = serde_json::json!({"compile": [
            {"write": {"path": "{outdir}/main.pdf", "text": "%PDF"}},
            {"write": {"path": "{outdir}/main.mfw", "text": record}},
        ]});
        let id = scripted(cx, "placed", &script.to_string());
        let said: Vec<_> = compile(cx, id)
            .compiled()
            .diagnostics
            .into_iter()
            .map(|d| format!("{}:{}: {}", d.path.unwrap_or_default(), d.line, d.message))
            .collect();
        let why = "there is no nowhere/index.html";
        assert_eq!(
            said,
            [
                format!("main.tex:11: widget one: {why}"),
                format!("sections/two.tex:7: widget two: {why}"),
                format!("main.tex:1: widget three: {why}"),
            ]
        );
    }

    /// What a compile tells is cut to the first diagnostics, the errors among
    /// them wherever they came, and its outcome, its output and the log count the
    /// rest.
    #[test]
    fn a_compile_with_many_diagnostics_tells_the_first_and_counts_the_rest() {
        let cx = &Service::new(ServiceConfig::scratch());
        let warning = |n| serde_json::json!({"err": format!("warning: main.tex:{n}: Overfull")});
        let warnings: Vec<_> = (1..=MAX_DIAGNOSTICS + 20).map(warning).collect();
        let mut fails = warnings.clone();
        fails.push(serde_json::json!({"err": "error: main.tex:7: Undefined control sequence"}));
        fails.push(serde_json::json!({"exit": 1}));
        let script = [warnings, fails].map(|run| serde_json::json!({"compile": run}).to_string());
        let id = scripted(cx, "many", &script.join("\n"));
        for (first, left, logged) in [
            (Severity::Warning, 20, ": 100 warnings and 20 more"),
            (
                Severity::Error,
                21,
                "main.tex failed: Undefined control sequence (main.tex:7)",
            ),
        ] {
            let ended = compile(cx, id).compiled();
            assert_eq!(ended.diagnostics.len(), MAX_DIAGNOSTICS);
            assert_eq!(ended.diagnostics[0].severity, first);
            assert_eq!(ended.truncated, left);
            let info = output_info(cx, id, Utf8UnixPath::new("main.tex"), None).unwrap();
            assert_eq!(info.diagnostics.diagnostics, ended.diagnostics);
            assert_eq!(info.diagnostics.truncated, left);
            let last = serde_json::json!({"kinds": ["compile"], "max": 1});
            let last = cx.log().tail(&serde_json::from_value(last).unwrap());
            let last = serde_json::to_value(&last[0]).unwrap();
            let message = last["message"].as_str().unwrap();
            assert!(message.ends_with(logged), "{message}");
            assert_eq!(last["kind"]["what"]["more"], 50 + left);
        }
    }

    #[test]
    fn output_info_tells_what_the_last_compile_left() {
        let cx = &Service::new(ServiceConfig::scratch());
        let main = Utf8UnixPath::new("main.tex");
        let id = scripted(
            cx,
            "info",
            r#"{"compile": [{"out": "a"}, {"out": "b"}, {"out": "c"}, {"write": {"path": "{outdir}/main.pdf", "text": "%PDF-1"}}]}"#,
        );
        let none = output_info(cx, id, main, Some(5)).unwrap();
        assert!(!none.diagnostics.compiled && none.last.is_none());
        assert_eq!((none.stamp, none.log), (None, None));
        let compiled = compile(cx, id).compiled();
        let info = output_info(cx, id, main, Some(2)).unwrap();
        assert!(info.diagnostics.compiled);
        assert_eq!(info.last.unwrap().status, JobStatus::Success);
        let stamp = info.stamp.unwrap();
        assert_eq!(stamp.bytes, 6);
        let pdf = compiled.pdf_path.unwrap();
        assert_eq!(PathBuf::from(stamp.path), PathBuf::from(pdf));
        assert_eq!(info.log.as_deref(), Some("b\nc"));
        assert!(output_info(cx, id, Utf8UnixPath::new("../escape.tex"), None).is_err());
    }

    const HANG: &str = r#"{"compile": [{"out": "started"}, {"hang": "pipes-open"}]}"#;

    #[test]
    fn engine_lines_reach_the_job_and_subscribers_while_it_runs() {
        let cx = &Service::new(ServiceConfig::scratch());
        let window = cx.attach(ClientKind::Window, "window");
        let events = window.subscribe();
        let id = scripted(
            cx,
            "stream",
            r#"{"compile": [{"out": "first"}, {"err": "second"}, {"sleep_ms": 1500}, {"write": {"path": "{outdir}/main.pdf", "text": "%PDF"}}]}"#,
        );
        let job = run(cx, id).job;
        let live = poll_until(cx, &job, |r| {
            // Two pipes, so in either order.
            ["first", "second"]
                .iter()
                .all(|&l| r.lines.iter().any(|have| have == l))
        });
        assert_eq!(live.status(), None, "{live:?}");
        let rec = poll_until(cx, &job, |_| false).compiled();
        assert!(rec.failure.is_none() && rec.pdf_path.is_some(), "{rec:?}");
        let mut heard: Vec<SessionEvent> = events
            .try_iter()
            .filter(|e| matches!(e, SessionEvent::Job { .. } | SessionEvent::JobLine { .. }))
            .collect();
        let state = |event: Option<SessionEvent>| match event {
            Some(SessionEvent::Job { job: j, .. }) => {
                let of = (j.id.as_str(), j.kind, j.main.as_str());
                assert_eq!(of, (job.as_str(), JobKind::Compile, "main.tex"));
                j.state
            }
            other => panic!("not the job: {other:?}"),
        };
        let JobState::Ended { outcome } = state(heard.pop()) else {
            panic!("its end comes last");
        };
        assert_eq!(outcome, JobOutcome::Compile(rec));
        let began = state(Some(heard.remove(0)));
        assert!(matches!(began, JobState::Running { .. }), "{began:?}");
        let mut lines: Vec<String> = heard
            .into_iter()
            .filter_map(|event| match event {
                SessionEvent::JobLine { text, .. } => Some(text),
                _ => None,
            })
            .filter(|text| ["first", "second"].contains(&text.as_str()))
            .collect();
        lines.sort();
        assert_eq!(lines, ["first", "second"], "each once");
    }

    #[test]
    fn a_failed_engine_reports_its_stderr_its_silence_or_what_it_lacked() {
        let cx = &Service::new(ServiceConfig::scratch());
        let id = scripted(
            cx,
            "failed",
            &concat!(
                r#"{"compile": [{"err": "WARNINGS"}, {"err": "error: main.tex:1: Undefined control sequence"}, {"exit": 1}]}"#,
                "\n",
                r#"{"compile": [{"exit": 3}]}"#,
                "\n",
                r#"{"compile": [{"err": "l.1 quoted"}, {"exit": 1}]}"#,
                "\n",
                r#"{"compile": [{"out": "l.1 quoted"}, {"exit": 1}]}"#,
                "\n",
                r#"{"compile": [{"err": "note: Running external tool xindy ..."}, {"err": "error: No such file or directory (os error 2)"}, {"exit": 1}]}"#,
            )
            .replace("WARNINGS", &"warning: a font path ".repeat(30)),
        );
        let undefined = "error: main.tex:1: Undefined control sequence";
        let silent = "the engine exited with code 3 and printed nothing";
        let unnamed = "the engine named no error";
        for (failure, error_line, message) in [
            (CompileFailure::EngineError, Some(undefined), undefined),
            (CompileFailure::EngineError, Some(silent), silent),
            (CompileFailure::EngineError, Some(unnamed), "l.1 quoted"),
            (CompileFailure::EngineError, Some(unnamed), unnamed),
            (
                CompileFailure::MissingDependency,
                None,
                "xindy is not installed: the engine runs it to finish this document. Install xindy and compile again.",
            ),
        ] {
            let rec = compile(cx, id).compiled();
            assert_eq!(
                (rec.failure, rec.message.as_str()),
                (Some(failure), message)
            );
            assert_eq!(rec.error_line.as_deref(), error_line);
        }
    }

    /// A session whose TeX folder is not there yet, and the engine's runs
    /// `script` that install it, played beside it.
    fn without_tex(name: &str, script: &[&str]) -> Service {
        let beside = crate::testing::folder(&format!("tex-{name}"));
        std::fs::write(beside.join("fake-engine.jsonl"), script.join("\n")).unwrap();
        let mut config = ServiceConfig::scratch();
        config.engine.tex = beside.join("tex");
        Service::new(config)
    }

    const INSTALLS: &str = r#"{"tex": [{"out": "progress waiting 0 0"}, {"out": "progress download 5 10"}, {"sleep_ms": 1000}, {"write": {"path": "{dir}/article.cls", "text": ""}}]}"#;
    const STUCK: &str = r#"{"tex": [{"out": "progress download 5 10"}, {"hang": "pipes-open"}]}"#;
    const NO_ROOM: &str =
        r#"{"tex": [{"err": "error: there is no room for the TeX files"}, {"exit": 1}]}"#;
    const WRITES: &str =
        r#"{"compile": [{"write": {"path": "{outdir}/main.pdf", "text": "%PDF"}}]}"#;

    /// What the session's log says of its TeX files.
    fn told_of_tex(cx: &Service) -> Vec<String> {
        let all = cx
            .log()
            .tail(&serde_json::from_value(serde_json::json!({})).unwrap());
        let of_tex = |e: &LogEntry| {
            let what = [
                log::SessionWhat::TexInstalling,
                log::SessionWhat::TexInstalled,
            ];
            matches!(&e.kind, LogKind::Session { what: w } if what.contains(w))
        };
        all.into_iter().filter(of_tex).map(|e| e.message).collect()
    }

    /// Polls `job` until its install downloads.
    fn downloading(cx: &Service, job: &str) -> JobRecord {
        let at = poll_until(cx, job, |r| {
            r.progress.tex_files.is_some_and(|t| t.done > 0)
        });
        assert_eq!(at.status(), None, "{at:?}");
        at
    }

    #[test]
    fn a_first_compile_installs_the_tex_files_then_compiles() {
        let cx = &without_tex("first", &[INSTALLS]);
        let id = scripted(cx, "first-compile", WRITES);
        let window = cx.attach(ClientKind::Window, "test");
        let events = window.subscribe();
        let started = run(cx, id);
        let install = started.tex_install.expect("the folder is not there");
        assert!(install.download_bytes > 0 && install.installed_bytes > 0);
        let progress = downloading(cx, &started.job).progress;
        assert_eq!(
            serde_json::to_value(&progress).unwrap(),
            serde_json::json!({
                "phase": "tex-files",
                "pass": 0,
                "texFiles": {"step": "download", "done": 5, "total": 10},
            })
        );
        let ended = poll_until(cx, &started.job, |_| false);
        assert_eq!(ended.progress.tex_files, None);
        assert_eq!(ended.status(), Some(JobStatus::Success), "{ended:?}");
        assert_eq!(told_of_tex(cx).len(), 2, "{:?}", told_of_tex(cx));
        // The time of the install is not the compile's.
        let since = events.try_iter().filter_map(|e| match e {
            SessionEvent::Job { job, .. } => match job.state {
                JobState::Running { since_ms } => Some(since_ms),
                _ => None,
            },
            _ => None,
        });
        let since: Vec<_> = since.collect();
        assert!(since[since.len() - 1] >= since[0] + 1000, "{since:?}");

        let next = run(cx, id);
        assert_eq!(next.tex_install, None);
        let ended = poll_until(cx, &next.job, |_| false);
        assert_eq!(ended.status(), Some(JobStatus::Success), "{ended:?}");
        assert_eq!(told_of_tex(cx).len(), 2);
    }

    #[test]
    fn a_cancelled_or_failed_install_ends_the_compile_and_the_next_one_installs() {
        let cx = &without_tex("again", &[STUCK, NO_ROOM, INSTALLS]);
        let id = scripted(cx, "install-again", WRITES);
        let job = run(cx, id).job;
        downloading(cx, &job);
        cancel(cx, &job).unwrap();
        let ended = poll_until(cx, &job, |_| false).compiled();
        assert_eq!(ended, CompileOutcome::cancelled());

        let ended = compile(cx, id).compiled();
        let why = "there is no room for the TeX files".to_owned();
        assert_eq!(ended, CompileOutcome::failed(CompileFailure::TexFiles, why));

        let ended = compile(cx, id).compiled();
        assert_eq!(ended.status, JobStatus::Success, "{ended:?}");
        let told = told_of_tex(cx);
        assert_eq!(told.len(), 5, "{told:?}");
        assert!(told[1].ends_with("cancelled"), "{told:?}");
        assert!(
            told[2].ends_with("there is no room for the TeX files"),
            "{told:?}"
        );
    }

    #[test]
    fn two_projects_that_compile_at_once_both_install_first() {
        let cx = &without_tex("both", &[INSTALLS]);
        let jobs = ["one", "two"].map(|name| {
            let id = scripted(cx, &format!("both-{name}"), WRITES);
            run(cx, id)
        });
        for started in jobs {
            assert!(started.tex_install.is_some());
            let ended = poll_until(cx, &started.job, |_| false);
            assert_eq!(ended.status(), Some(JobStatus::Success), "{ended:?}");
        }
    }

    /// Holds the outputs flock of `main.tex` of `id`, as a compile in
    /// another process would, until the file drops.
    fn hold_lock(cx: &Service, id: RootId) -> std::fs::File {
        let p = &cx.project(id).unwrap();
        let o = outputs::outputs_of(p, Utf8UnixPath::new("main.tex")).unwrap();
        outputs::lock(&o, &CancelToken::new(), &mut || {})
            .unwrap()
            .unwrap()
    }

    /// A start's prechecks see what a client wrote right before it, which the
    /// project's watcher has not told of yet. A queued run has the findings of
    /// the last start that joined it.
    #[test]
    fn prechecks_see_the_files_as_just_written() {
        // The TeX files have no maleficium-interactive.sty.
        let cx = &Service::new(ServiceConfig::scratch());
        let id = scripted(cx, "just-written", r#"{"compile": [{"exit": 0}]}"#);
        let root = cx.project(id).unwrap().root().to_owned();
        let text = "\\usepackage{maleficium-interactive}";
        std::fs::write(root.join("main.tex"), text).unwrap();

        let by = &cx.attach(ClientKind::Window, "test");
        let call = |op: &str, mut params: serde_json::Value| {
            params["rootId"] = serde_json::json!(id);
            crate::testing::call(by, op, params)
        };
        call("fileStat", serde_json::json!({"rel": "main.tex"}));
        assert!(crate::session::is_watched(cx, id));
        let start = || match call("compileStart", serde_json::json!({})) {
            Response::CompileStart(started) => started,
            other => panic!("{other:?}"),
        };
        let missing = || start().prechecks.len();
        assert_eq!(missing(), 1);
        let main = serde_json::json!({"mainRel": "main.tex"});
        call("packageAddInteractive", main);
        assert_eq!(missing(), 0, "added");
        let sty = "maleficium-interactive.sty";
        call("fileTrash", serde_json::json!({"rel": sty, "confirm": sty}));
        assert_eq!(missing(), 1, "deleted");
        let save = serde_json::json!({"rel": "main.tex", "text": "x", "base": text});
        call("fileSave", save);
        assert_eq!(missing(), 0, "no longer asked for");

        let lock = hold_lock(cx, id);
        assert_eq!([missing(), missing()], [0, 0], "one runs, one waits");
        let save = serde_json::json!({"rel": "main.tex", "text": text, "base": "x"});
        call("fileSave", save);
        let joined = start();
        assert!(joined.joined && joined.prechecks.len() == 1, "{joined:?}");
        let info = crate::session::info(cx);
        let mut held = info.projects[0].compiles.iter();
        let held = held.find(|c| c.id == joined.job).unwrap();
        assert_eq!(held.prechecks, joined.prechecks);
        drop(lock);
    }

    /// One slot per main: a start while a compile runs queues one run, which
    /// later starts join, and a cancel of it leaves the running one alone. A
    /// client's compile holds its project, one remembered by an earlier
    /// session too. Two services on one root take turns on the outputs flock.
    #[test]
    fn starts_join_the_queued_run_and_services_take_turns() {
        let cx = &Service::new(ServiceConfig::scratch());
        let id = scripted(cx, "join", r#"{"compile": [{"exit": 0}]}"#);
        let root = cx.project(id).unwrap().root().to_owned();
        let cx = &Service::new(cx.0.config.clone());
        let clients = [ClientKind::Agent, ClientKind::Window].map(|kind| cx.attach(kind, "test"));
        let lock = hold_lock(cx, id);
        let [a, b, c] = [0, 1, 0].map(|n: usize| {
            let params = serde_json::json!({"rootId": id});
            match crate::testing::call(&clients[n], "compileStart", params) {
                Response::CompileStart(started) => started,
                other => panic!("{other:?}"),
            }
        });
        let info = crate::session::info(cx);
        let held: Vec<_> = clients.iter().map(Attached::id).collect();
        assert_eq!(info.projects[0].clients, held);
        assert!(!a.joined, "{a:?}");
        assert!(!b.joined && b.job != a.job, "a runs: {b:?}");
        assert!(c.joined && c.job == b.job, "b waits: {c:?}");
        cancel(cx, &b.job).unwrap();
        assert_eq!(compile_status(cx, &b.job), JobStatus::Cancelled);
        assert_eq!(cancel(cx, &b.job).unwrap_err(), "nothing to cancel");
        assert_eq!(poll(cx, &a.job, 0, 0).unwrap().status(), None, "a runs on");
        let d = run(cx, id);
        assert!(!d.joined && d.job != b.job, "b was cancelled: {d:?}");
        drop(lock);
        assert_eq!(compile_status(cx, &d.job), JobStatus::Success);
        assert_eq!(runs(&root, "compile"), 2, "a, then the queued d");
        // Whoever started a may ask how it ended after later compiles, but not
        // after ever so many.
        for _ in 2..FINISHED_KEPT {
            compile(cx, id);
        }
        assert_eq!(compile_status(cx, &a.job), JobStatus::Success);
        compile(cx, id);
        assert!(poll(cx, &a.job, 0, 0).is_err());

        let other = &Service::new(ServiceConfig::scratch());
        let id = scripted(
            cx,
            "turns",
            concat!(
                r#"{"compile": [{"out": "started"}, {"hang": "pipes-open"}]}"#,
                "\n",
                r#"{"compile": [{"exit": 0}]}"#
            ),
        );
        let root = cx.project(id).unwrap().root().to_owned();
        other.open(&root.to_string_lossy()).unwrap();
        let first = run(cx, id).job;
        poll_until(cx, &first, |r| r.lines.iter().any(|l| l == "started"));
        let second = run(other, id).job;
        let waiting = poll_until(other, &second, |r| {
            r.lines
                .iter()
                .any(|l| l.starts_with("waiting for another compile"))
        });
        assert_eq!(waiting.status(), None, "{waiting:?}");
        assert_eq!(
            runs(&root, "compile"),
            1,
            "the second service waits its turn"
        );
        cancel(cx, &first).unwrap();
        assert_eq!(compile_status(other, &second), JobStatus::Success);
        assert_eq!(runs(&root, "compile"), 2);
    }

    /// Two projects that overlap share one main file, and its compiles run in
    /// the order they were asked for, whichever project asks. Each project joins
    /// only its own queued run, whose events carry that project and its path,
    /// and a cancelled one ends at once. However often one compiles, the last
    /// compile of the other stays.
    #[test]
    fn compiles_of_one_file_take_turns_across_projects() {
        let cx = &Service::new(ServiceConfig::scratch());
        let inner = scripted(cx, "overlap/paper", r#"{"compile": [{"exit": 0}]}"#);
        let dir = cx.project(inner).unwrap().root().to_owned();
        let above = dir.parent().unwrap().to_string_lossy();
        let outer = cx.open(&above).unwrap().id();
        let ask = |id: RootId| {
            let main = if id == inner {
                "main.tex"
            } else {
                "paper/main.tex"
            };
            start(cx, id, Utf8UnixPath::new(main), Actor::User).unwrap()
        };
        let window = cx.attach(ClientKind::Window, "window");
        let events = window.subscribe();
        for round in 0..5 {
            for (one, other) in [(outer, inner), (inner, outer)] {
                let lock = hold_lock(cx, inner);
                let asked = [ask(one), ask(other), ask(one)];
                let joined = [ask(other), ask(one)].map(|s| s.job);
                drop(lock);
                let [_, second, third] = &asked;
                assert_eq!([&joined[0], &joined[1]], [&second.job, &third.job]);
                assert_eq!(compile_status(cx, &third.job), JobStatus::Success);
                assert_eq!(compile_status(cx, &second.job), JobStatus::Success);
                let ended = events.try_iter().filter_map(|event| match event {
                    SessionEvent::Job { job, root_id, .. } => {
                        let ended = matches!(job.state, JobState::Ended { .. });
                        ended.then_some((job.id, root_id, job.main))
                    }
                    _ => None,
                });
                let want = asked.iter().zip([one, other, one]);
                let want = want.map(|(s, id)| (s.job.clone(), id, s.main_rel.clone()));
                assert_eq!(
                    ended.collect::<Vec<_>>(),
                    want.collect::<Vec<_>>(),
                    "round {round}"
                );
            }
        }

        let theirs = ask(inner).job;
        compile_status(cx, &theirs);
        for _ in 0..=FINISHED_KEPT {
            compile_status(cx, &ask(outer).job);
        }
        let (_, told) = compiles(cx);
        let mut ended = told.iter().filter(|(root, _)| *root == inner);
        assert_eq!(ended.next().map(|(_, job)| &job.id), Some(&theirs));
        assert!(ended.next().is_none(), "only its last");

        std::fs::write(dir.join("fake-engine.jsonl"), HANG).unwrap();
        let [running, waiting, last] = [outer, inner, outer].map(|id| ask(id).job);
        cancel(cx, &waiting).unwrap();
        let status = |job: &str| poll(cx, job, 0, 0).unwrap().status();
        assert_eq!(status(&waiting), Some(JobStatus::Cancelled));
        assert_eq!((status(&running), status(&last)), (None, None));
        cx.shutdown();
        assert_eq!(status(&last), Some(JobStatus::Cancelled));
        assert_eq!(compile_status(cx, &running), JobStatus::Cancelled);
    }

    /// How `job` ended, waiting for it.
    fn compile_status(cx: &Service, job: &str) -> JobStatus {
        poll(cx, job, 30_000, 50)
            .unwrap()
            .status()
            .expect("it ended")
    }

    /// Bundle and preview exports run as jobs in one slot per destination: a
    /// second start queues behind the running export and a third joins the
    /// queued one running the same export, another export supersedes the
    /// queued one, and a cancel stops a queued job at once and a running one
    /// through its conversion. An export reads the compiled outputs under the
    /// outputs flock, waiting (cancellably) for a compile holding it, and
    /// converts without it. An export of a pdf older than the last
    /// compile says so. While the engine writes a pdf, and once it was stopped
    /// there, an export has the pdf before it.
    #[test]
    fn exports_are_jobs_per_destination_and_a_cancel_stops_the_conversion() {
        let cx = &Service::new(ServiceConfig::scratch());
        let main = Utf8UnixPath::new("main.tex");
        let page = r#"<article class="ltx_document"><h1 class="ltx_title ltx_title_document">A</h1></article>"#;
        let id = scripted(
            cx,
            "exports",
            &serde_json::json!({"convert": [{"write": {"path": "{out}", "text": page}}]})
                .to_string(),
        );
        let root = cx.project(id).unwrap().root().to_owned();
        let o = outputs::outputs_of(&cx.project(id).unwrap(), main).unwrap();
        std::fs::create_dir_all(&o.outdir).unwrap();
        std::fs::write(o.outdir.join("main.pdf"), "%PDF%%EOF").unwrap();
        let out = mfw_project::test_scratch::dir("exports-out");
        std::fs::create_dir_all(&out).unwrap();
        let path = out.join("job.html").to_string_lossy().into_owned();
        let bundle = || {
            Export::Bundle(BundleDest {
                path: path.clone(),
                profile: BundleProfile::SingleFile,
                overwrite: true,
            })
        };
        let start = |e: Export| start_export(cx, id, main, e, Actor::User).unwrap();
        let exported = |job: &str| match poll(cx, job, 30_000, 0).unwrap().outcome {
            Some(JobOutcome::Export(o)) => o,
            other => panic!("not a finished export: {other:?}"),
        };
        let window = cx.attach(ClientKind::Window, "window");
        let events = window.subscribe();
        let done = exported(&start(bundle()).job);
        assert_eq!(done.status, JobStatus::Success, "{done:?}");
        // Its outcome reaches subscribers under the main it exports.
        let Some(SessionEvent::Job { job, .. }) = events
            .try_iter()
            .filter(|event| matches!(event, SessionEvent::Job { .. }))
            .last()
        else {
            panic!("no job event");
        };
        assert_eq!((job.kind, job.main.as_str()), (JobKind::Bundle, "main.tex"));
        let outcome = JobOutcome::Export(done.clone());
        assert_eq!(job.state, JobState::Ended { outcome });
        assert!(std::path::Path::new(&done.exported.unwrap().path).is_file());
        let preview = exported(&start(Export::Page(PageFor::Reader)).job);
        assert_eq!(preview.status, JobStatus::Success, "{preview:?}");

        let play = |compile: &str, convert_ms: u64| {
            let convert = serde_json::json!({"convert": [
                {"sleep_ms": convert_ms},
                {"write": {"path": "{out}", "text": page}},
            ]});
            let script = format!("{compile}\n{convert}");
            std::fs::write(root.join("fake-engine.jsonl"), script).unwrap();
        };
        let warned = |job: &str| {
            let done = exported(job);
            let wrote = done.exported.unwrap_or_else(|| panic!("{}", done.message));
            let mut of_compile = wrote
                .warnings
                .into_iter()
                .filter(|w| w.kind == BundleWarningKind::EarlierCompile);
            of_compile.next().map(|w| w.message)
        };
        let export_pdf = || {
            let pdf = Request::ExportPdf(ExportPdfParams {
                root_id: id,
                main_rel: serde_json::from_value("main.tex".into()).unwrap(),
                dest: out.join("job.pdf").to_string_lossy().into_owned(),
                overwrite: true,
            });
            match cx.attach(ClientKind::Window, "window").call(pdf)? {
                Response::ExportPdf(ExportAnswer::Done(pdf)) => Ok(pdf),
                other => panic!("{other:?}"),
            }
        };
        let folder = || {
            Export::Bundle(BundleDest {
                path: out.join("job").to_string_lossy().into_owned(),
                profile: BundleProfile::Folder,
                overwrite: true,
            })
        };
        // Each kind of export of the pdf there is says it is old, or none does.
        let expect = |old: bool, when: &str| {
            let pdf = export_pdf().unwrap_or_else(|e: String| panic!("{when}: {e}"));
            let mut said = vec![pdf.warning];
            for page in [folder(), bundle(), Export::Page(PageFor::Reader)] {
                said.push(warned(&start(page).job));
            }
            let older = |s: &Option<String>| {
                s.as_ref()
                    .is_some_and(|s| s.contains("is older than the last compile of main.tex"))
            };
            assert!(
                said.iter().all(|s| s.is_some() == old && older(s) == old),
                "{when}: {said:?}"
            );
        };
        let pdf = o.outdir.join("main.pdf");
        let good =
            r#"{"compile": [{"write": {"path": "{outdir}/main.pdf", "text": "%PDF good%%EOF"}}]}"#;
        let fails = r#"{"compile": [{"exit": 1}]}"#;
        let line = |job: &str, start: &str| {
            let rec = poll_until(cx, job, |r| r.lines.iter().any(|l| l.starts_with(start)));
            assert_eq!(rec.status(), None, "{start}: {rec:?}");
        };
        expect(false, "no compile yet");
        play(good, 0);
        assert_eq!(compile(cx, id).status(), Some(JobStatus::Success));
        expect(false, "succeeded");
        play(fails, 0);
        assert_eq!(compile(cx, id).status(), Some(JobStatus::Failed));
        expect(true, "failed");
        std::fs::write(&pdf, "%PDF other%%EOF").unwrap();
        expect(false, "another process compiled after the failure");
        play(HANG, 0);
        let job = run(cx, id).job;
        line(&job, "started");
        cancel(cx, &job).unwrap();
        assert_eq!(compile_status(cx, &job), JobStatus::Cancelled);
        expect(true, "cancelled while it ran");
        // The engine is in the middle of the pdf or has written it whole, then is
        // stopped there. No run that did not end well leaves its pdf: the
        // pdf before it exports, during the run and after.
        let writes = |step: &str| {
            let write = serde_json::json!({"path": "{outdir}/main.pdf", "text": "%PDF next%%EOF"});
            serde_json::json!({"compile": [{step: write}, {"out": "started"}, {"hang": "pipes-open"}]})
                .to_string()
        };
        for step in ["write_partial", "write"] {
            play(&writes(step), 0);
            let job = run(cx, id).job;
            line(&job, "started");
            export_pdf().unwrap_or_else(|e| panic!("{step}, running: {e}"));
            cancel(cx, &job).unwrap();
            assert_eq!(compile_status(cx, &job), JobStatus::Cancelled);
            expect(true, step);
            for file in ["job.pdf", "job/paper.pdf"] {
                let copied = std::fs::read(out.join(file)).unwrap();
                assert_eq!(copied, b"%PDF other%%EOF", "{step}: {file}");
            }
        }
        play(good, 0);
        assert_eq!(compile(cx, id).status(), Some(JobStatus::Success));
        // One cancelled while another process's compile holds the lock never ran.
        let lock = hold_lock(cx, id);
        let job = run(cx, id).job;
        line(&job, "waiting for another compile");
        cancel(cx, &job).unwrap();
        assert_eq!(compile_status(cx, &job), JobStatus::Cancelled);
        drop(lock);
        expect(false, "cancelled before it ran");
        // A good compile ends, and the main file is renamed, while a page of
        // the pdf before it is converted.
        play(good, 1500);
        let before = runs(&root, "convert");
        let slow = start(bundle()).job;
        let t0 = Instant::now();
        while runs(&root, "convert") == before && t0.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(compile(cx, id).status(), Some(JobStatus::Success));
        std::fs::rename(root.join("main.tex"), root.join("renamed.tex")).unwrap();
        assert_eq!(poll(cx, &slow, 0, 0).unwrap().status(), None);
        assert!(warned(&slow).is_some(), "compiled during the conversion");
        std::fs::rename(root.join("renamed.tex"), root.join("main.tex")).unwrap();

        std::fs::write(
            root.join("fake-engine.jsonl"),
            r#"{"convert": [{"hang": "pipes-open"}]}"#,
        )
        .unwrap();
        let before = runs(&root, "convert");
        let lock = hold_lock(cx, id);
        let waiting = start(bundle());
        cancel(cx, &waiting.job).unwrap();
        assert_eq!(exported(&waiting.job).status, JobStatus::Cancelled);
        let held = start(bundle());
        std::thread::sleep(Duration::from_millis(300));
        let is_started = || runs(&root, "convert") > before;
        assert!(!is_started(), "the read waits for the compile");
        lock.unlock().unwrap();
        let t0 = Instant::now();
        while !is_started() && t0.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(is_started(), "released, the export reads and converts");
        lock.try_lock()
            .expect("no export holds the flock while it converts");
        drop(lock);
        cancel(cx, &held.job).unwrap();
        assert_eq!(exported(&held.job).status, JobStatus::Cancelled);

        let running = start(bundle());
        let queued = start(bundle());
        let joined = start(bundle());
        assert!(!queued.joined && queued.job != running.job, "{queued:?}");
        assert!(joined.joined && joined.job == queued.job, "{joined:?}");
        cancel(cx, &queued.job).unwrap();
        assert_eq!(exported(&queued.job).status, JobStatus::Cancelled);
        let t0 = Instant::now();
        cancel(cx, &running.job).unwrap();
        let stopped = exported(&running.job);
        assert_eq!(stopped.status, JobStatus::Cancelled, "{stopped:?}");
        assert_eq!(stopped.message, "export cancelled");
        assert!(t0.elapsed() < Duration::from_secs(10));
    }

    /// The app keeps the page of each good compile: the next compile stops the
    /// one still being made, but not one that somebody asked for, and a compile
    /// that fails leaves the page there.
    #[test]
    fn each_good_compile_leaves_its_page() {
        let cx = &Service::new(ServiceConfig {
            private: None,
            ..ServiceConfig::scratch()
        });
        let main = Utf8UnixPath::new("main.tex");
        let id = scripted(cx, "pages", "");
        let root = cx.project(id).unwrap().root().to_owned();
        let play = |compile: serde_json::Value, title: &str, convert_ms: u64| {
            let page = format!(
                r#"<article class="ltx_document"><h1 class="ltx_title ltx_title_document">{title}</h1></article>"#
            );
            let convert = serde_json::json!([
                {"sleep_ms": convert_ms},
                {"write": {"path": "{out}", "text": page}},
            ]);
            let script = format!(
                "{}\n{}",
                serde_json::json!({ "compile": compile }),
                serde_json::json!({ "convert": convert })
            );
            std::fs::write(root.join("fake-engine.jsonl"), script).unwrap();
        };
        let good =
            || serde_json::json!([{"write": {"path": "{outdir}/main.pdf", "text": "%PDF%%EOF"}}]);
        let page = Export::Page(PageFor::Compile)
            .dest(&cx.project(id).unwrap(), main)
            .unwrap();
        let shows = |title: &str| {
            let t0 = Instant::now();
            let has = || std::fs::read_to_string(&page).is_ok_and(|p| p.contains(title));
            while !(has() && cx.jobs().is_idle()) && t0.elapsed() < Duration::from_secs(20) {
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(has(), "no page with {title}");
        };
        let converting = |before: usize| {
            let t0 = Instant::now();
            while runs(&root, "convert") == before && t0.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(10));
            }
        };

        play(good(), "First", 0);
        assert_eq!(compile(cx, id).status(), Some(JobStatus::Success));
        shows("First");
        let made = runs(&root, "convert");
        assert!(
            article(cx, id, main, Actor::User)
                .unwrap()
                .html
                .contains("First")
        );
        assert_eq!(
            runs(&root, "convert"),
            made,
            "the tab shows the page there is"
        );

        play(serde_json::json!([{"exit": 1}]), "Failed", 0);
        assert_eq!(compile(cx, id).status(), Some(JobStatus::Failed));
        shows("First");
        assert_eq!(runs(&root, "convert"), made, "a failed compile has no page");

        play(good(), "Slow", 60_000);
        assert_eq!(compile(cx, id).status(), Some(JobStatus::Success));
        converting(made);
        play(good(), "Second", 0);
        assert_eq!(compile(cx, id).status(), Some(JobStatus::Success));
        shows("Second");

        // Two ask for the page while it waits: one job, for the browser.
        let made = runs(&root, "convert");
        play(good(), "Third", 1500);
        std::fs::write(&page, "").unwrap();
        std::fs::remove_file(&page).unwrap();
        let ask = |whom| start_export(cx, id, main, Export::Page(whom), Actor::User).unwrap();
        let asked = ask(PageFor::Reader);
        converting(made);
        let queued = ask(PageFor::Compile);
        let joined = ask(PageFor::Reader);
        assert!(joined.joined && joined.job == queued.job, "{joined:?}");
        play(good(), "Fourth", 0);
        assert_eq!(compile(cx, id).status(), Some(JobStatus::Success));
        let ended = poll(cx, &asked.job, 30_000, 0).unwrap();
        assert_eq!(ended.status(), Some(JobStatus::Success), "{ended:?}");
        shows("Fourth");
    }
}
