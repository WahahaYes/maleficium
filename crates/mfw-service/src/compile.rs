//! Compile and export jobs against explicit session roots: one slot per
//! `(root, main)` runs the one compile sequence on a worker thread, under
//! the outputs flock, and one slot per `(root, dest)` runs bundle exports
//! and browser previews, which take the flock only to read the compiled
//! outputs. Each slot has at most one run queued behind it. A
//! compile start joins the running job only when nothing changed since it
//! began; jobs are polled or cancelled by id.

use crate::{Actor, Service};
use serde::Serialize;
use ts_rs::TS;
use typed_path::{Utf8UnixPath, Utf8UnixPathBuf};

use std::collections::{BTreeSet, HashMap};
use std::hash::{BuildHasher, RandomState};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use mfw_structure::{
    CompileLine, CompilePhase, CompileStream, Diagnostic, FetchOutcome, Finding, LineSignal,
    MissingDependency, Severity,
};

use crate::log::{CompileWhat, LogEntry, LogKind};
use crate::session::{Bus, JobKind, JobUpdate, SessionEvent};
use mfw_papers::bundle::{BundleExported, BundleWarning, BundleWarningKind, Export};
use mfw_papers::widgets::{self, Paper};
use mfw_project::engine::{self, Ending, failure_text};
use mfw_project::outputs::{self, MainOutputs, OutputStamp};
use mfw_project::proc::CancelToken;
use mfw_project::structure::{self, Diagnostics};
use mfw_project::{Project, RootId};

/// One compile timeout for every caller: a job and the CLI export both
/// give the engine this long before killing it.
pub(crate) const COMPILE_TIMEOUT_SECS: u64 = 120;

/// The longest a [`poll`] waits for a running job to finish.
pub(crate) const MAX_POLL_WAIT_MS: u64 = 60_000;

/// How a compile job resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum JobStatus {
    Running,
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
    /// The engine could not get a dependency; the outcome's `missing` says which.
    MissingDependency,
    /// The run was cancelled or superseded before it finished.
    Cancelled,
}

/// How a finished compile ended.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CompileOutcome {
    /// Never [`JobStatus::Running`].
    pub status: JobStatus,
    /// Why there is no pdf; `None` on success.
    pub failure: Option<CompileFailure>,
    /// The failure (or cancel) in a sentence; empty on success.
    pub message: String,
    /// The dependency the run lacked, when that is why it failed (or the
    /// bundle changed under a clean run).
    pub missing: Option<MissingDependency>,
    /// The structure and widget diagnostics read after the compile.
    pub diagnostics: Vec<Diagnostic>,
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
            missing: None,
            diagnostics: Vec::new(),
            pdf_path: None,
        }
    }
}

/// How a finished export ended.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ExportOutcome {
    /// Never [`JobStatus::Running`].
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

/// How far a job got: the latest phase its lines signalled, and the TeX
/// support files it downloaded on the way.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    /// `None` until the engine reports a phase.
    pub phase: Option<CompilePhase>,
    /// What the phase is about (a rerun's reason, a tool or file name).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub detail: Option<String>,
    /// Files downloaded so far.
    pub fetched: u32,
    /// Downloads that failed so far.
    pub fetch_failed: u32,
}

impl Progress {
    /// Fold one line's signal in.
    fn note(&mut self, signal: Option<&LineSignal>) {
        match signal {
            Some(LineSignal::Phase { phase, detail }) => {
                self.phase = Some(*phase);
                self.detail = detail.clone();
            }
            Some(LineSignal::Fetch {
                outcome: FetchOutcome::Fetched,
                ..
            }) => self.fetched += 1,
            Some(LineSignal::Fetch {
                outcome: FetchOutcome::Failed,
                ..
            }) => self.fetch_failed += 1,
            None => {}
        }
    }
}

/// What a start answers.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct JobStarted {
    /// The job to poll: a new one, or the one it joined.
    pub job: String,
    /// The main file the job compiles or exports (root-relative).
    #[ts(as = "String")]
    pub main_rel: Utf8UnixPathBuf,
    pub joined: bool,
    /// The prechecks' findings, which inform and never block. None does not
    /// mean nothing is missing: packages are checked only once a compile has
    /// cached the package list, and a failed check reports nothing. An export
    /// has none.
    pub prechecks: Vec<Finding>,
    /// Files of the project whose unsaved text, in any client, differs from
    /// the disk the job reads.
    #[ts(as = "Vec<String>")]
    pub unsaved: Vec<Utf8UnixPathBuf>,
}

/// A slot: a compile's session root and main file (root-relative), or an
/// export's session root and absolute destination.
#[derive(Clone, PartialEq, Eq, Hash)]
enum SlotKey {
    Compile(RootId, Utf8UnixPathBuf),
    Export(RootId, std::path::PathBuf),
}

impl SlotKey {
    fn root(&self) -> RootId {
        match self {
            SlotKey::Compile(root, _) | SlotKey::Export(root, _) => *root,
        }
    }
}

/// What a job runs.
#[derive(Clone, PartialEq)]
enum Task {
    Compile { out: MainOutputs, timeout_secs: u64 },
    Export(Export),
}

impl Task {
    fn kind(&self) -> JobKind {
        match self {
            Task::Compile { .. } => JobKind::Compile,
            Task::Export(Export::Bundle(_)) => JobKind::Bundle,
            Task::Export(Export::Preview { .. }) => JobKind::Preview,
        }
    }

    /// What the log's entries of job `id` of `main` are about, before it ended.
    fn log_kind(&self, id: &str, main: &Utf8UnixPath, prechecks: &[Finding]) -> LogKind {
        let (job, main) = (Some(id.to_owned()), Some(main.to_owned()));
        match self {
            Task::Compile { .. } => {
                let prechecks = prechecks.to_vec();
                let what = CompileWhat::Started { prechecks };
                LogKind::Compile { job, main, what }
            }
            Task::Export(export) => {
                let what = export.into();
                LogKind::Export { job, main, what }
            }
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
            Task::Compile { .. } => JobOutcome::Compile(CompileOutcome::ended(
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

/// One run a worker takes: the job, its cancel and what it runs.
struct Run {
    job: String,
    cancel: CancelToken,
    task: Task,
    main: Utf8UnixPathBuf,
    actor: Actor,
    prechecks: Vec<Finding>,
    /// It waited behind another run, so nobody started it just now.
    queued: bool,
}

struct Job {
    slot: SlotKey,
    task: Task,
    /// The main file it compiles or exports (root-relative).
    main: Utf8UnixPathBuf,
    actor: Actor,
    /// What the start's prechecks found.
    prechecks: Vec<Finding>,
    /// Fired by cancel: the running engine or convert child is killed, and
    /// no later run spawns.
    cancel: CancelToken,
    /// When the job was started (queued: when it left the queue).
    started_at: SystemTime,
    lines: Vec<String>,
    progress: Progress,
    outcome: Option<JobOutcome>,
}

impl Job {
    fn new(
        slot: SlotKey,
        task: Task,
        main: Utf8UnixPathBuf,
        actor: Actor,
        prechecks: Vec<Finding>,
    ) -> Self {
        Self {
            slot,
            task,
            main,
            actor,
            prechecks,
            cancel: CancelToken::new(),
            started_at: SystemTime::now(),
            lines: Vec::new(),
            progress: Progress::default(),
            outcome: None,
        }
    }

    /// Every line once finished; the last `tail` while running.
    fn record(&self, tail: usize) -> JobRecord {
        let start = match self.outcome {
            Some(_) => 0,
            None => self.lines.len().saturating_sub(tail.max(1)),
        };
        JobRecord {
            lines: self.lines[start..].to_vec(),
            progress: self.progress.clone(),
            outcome: self.outcome.clone(),
        }
    }

    /// What a worker runs for job `id`, which was `queued` or not.
    fn run(&self, id: &str, queued: bool) -> Run {
        Run {
            job: id.to_string(),
            cancel: self.cancel.clone(),
            task: self.task.clone(),
            main: self.main.clone(),
            actor: self.actor,
            prechecks: self.prechecks.clone(),
            queued,
        }
    }

    /// The session event of job `id` moving on by `update`.
    fn event(&self, id: &str, update: JobUpdate) -> SessionEvent {
        SessionEvent::Job {
            job: id.to_string(),
            kind: self.task.kind(),
            root: self.slot.root().to_string(),
            main: self.main.to_string(),
            actor: self.actor,
            update,
        }
    }
}

/// One slot's jobs: the running one, the one queued behind it,
/// and the last finished one (the only finished job kept). A compile slot
/// keeps when the pdf its last compile that ran left was written, and whether
/// that compile succeeded.
#[derive(Default)]
struct Slot {
    running: Option<String>,
    queued: Option<String>,
    last: Option<String>,
    left: Option<(SystemTime, bool)>,
}

#[derive(Default)]
struct Registry {
    jobs: HashMap<String, Job>,
    slots: HashMap<SlotKey, Slot>,
}

impl Registry {
    /// Settle `id` with `outcome`, published on `bus`: it leaves its slot's
    /// running or queued place and becomes the slot's last job, dropping
    /// the one before.
    fn finish(&mut self, id: &str, outcome: JobOutcome, bus: &Bus) {
        let Some(job) = self.jobs.get_mut(id) else {
            return;
        };
        bus.publish(&job.event(id, JobUpdate::Done(outcome.clone())));
        job.outcome = Some(outcome);
        let Some(slot) = self.slots.get_mut(&job.slot) else {
            return;
        };
        for place in [&mut slot.running, &mut slot.queued] {
            if place.as_deref() == Some(id) {
                *place = None;
            }
        }
        if let Some(old) = slot.last.replace(id.to_string()) {
            self.jobs.remove(&old);
        }
    }

    /// Fire `id`'s cancel; a queued job settles at once, as it never ran,
    /// cancelled for `why`. Its entry is the caller's to log, once the
    /// registry is unlocked.
    fn stop(&mut self, id: &str, why: &str, bus: &Bus) -> Option<LogEntry> {
        let job = self.jobs.get(id)?;
        job.cancel.cancel();
        if self.slots.get(&job.slot)?.queued.as_deref() != Some(id) {
            return None;
        }
        let outcome = job.task.ended(JobStatus::Cancelled, why);
        let root = job.slot.root();
        let kind = job.task.log_kind(id, &job.main, &job.prechecks);
        let entry = LogEntry::ended(Actor::App, root, kind, &outcome, 0.0);
        self.finish(id, outcome, bus);
        Some(entry)
    }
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
    /// The registry, locked; a poisoned lock still holds it.
    fn reg(&self) -> MutexGuard<'_, Registry> {
        self.reg.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether no job runs or waits to.
    pub(crate) fn is_idle(&self) -> bool {
        self.reg().jobs.values().all(|job| job.outcome.is_some())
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

/// Keep the engine log one compile wrote.
fn settle(out: &MainOutputs, c: &engine::Compiled) {
    outputs::write_engine_log(&outputs::log_file(&out.outdir, &out.main_file), &c.texts());
}

/// The outcome of the engine's run, before diagnostics: the pdf on success,
/// otherwise why there is none.
fn outcome_of(
    out: &MainOutputs,
    compiled: Result<&engine::Compiled, String>,
    timeout_secs: u64,
) -> CompileOutcome {
    let c = match compiled {
        Ok(c) => c,
        Err(message) => return CompileOutcome::failed(CompileFailure::SpawnFailed, message),
    };
    let (failure, message) = match c.status {
        Ending::Success => (None, String::new()),
        Ending::Failed if c.missing.is_some() => {
            (Some(CompileFailure::MissingDependency), failure_text(c))
        }
        Ending::Failed => (Some(CompileFailure::EngineError), failure_text(c)),
        Ending::TimedOut => (
            Some(CompileFailure::EngineError),
            format!("compile timed out after {timeout_secs}s (engine produced no exit — killed)"),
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
        missing: c.missing.clone(),
        diagnostics: Vec::new(),
        pdf_path: (c.status == Ending::Success).then(|| {
            out.outdir
                .join(&out.pdf_name)
                .to_string_lossy()
                .into_owned()
        }),
    }
}

/// Dates `file` far in the past and returns the date the disk keeps: any
/// later write changes it, however coarse the disk's clock is. `None`
/// without the file.
fn backdate(file: &std::path::Path) -> Option<SystemTime> {
    let f = std::fs::File::options().write(true).open(file).ok()?;
    if let Err(e) = f.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000)) {
        eprintln!("cannot backdate {}: {e}", file.display());
    }
    f.metadata().ok()?.modified().ok()
}

/// The engine's run, with the paper's sidecar as it leaves it. A sidecar that
/// reads outlives a failed run; one that does not read is cleared first, so
/// its error ends with this run.
fn run_engine(
    cx: &Service,
    out: &MainOutputs,
    cancel: &CancelToken,
    timeout_secs: u64,
    on_line: &mut dyn FnMut(&CompileLine),
) -> Result<engine::Compiled, String> {
    cx.engine().require_exe()?;
    let sidecar = widgets::sidecar_file(out);
    if widgets::recorded(out).is_err() {
        outputs::clear(&sidecar);
    }
    let backdated = backdate(&sidecar);
    let compiled = engine::compile(out, cx.dirs(), cx.engine(), cancel, timeout_secs, on_line)?;
    // A good run that wrote no sidecar: the document does not load the
    // package, so the paper has no widgets.
    let untouched = std::fs::metadata(&sidecar).and_then(|m| m.modified()).ok() == backdated;
    if compiled.status == Ending::Success && untouched {
        outputs::clear(&sidecar);
    }
    Ok(compiled)
}

/// The one compile sequence: the engine, its log kept, and diagnostics after
/// every compile.
fn sequence(
    cx: &Service,
    root_id: RootId,
    main_rel: &Utf8UnixPath,
    out: &MainOutputs,
    cancel: &CancelToken,
    timeout_secs: u64,
    on_line: &mut dyn FnMut(&CompileLine),
) -> CompileOutcome {
    let mut compiled = run_engine(cx, out, cancel, timeout_secs, on_line);
    if cancel.is_cancelled() {
        compiled = Ok(cancelled_compile());
    }
    if let Ok(c) = &compiled {
        settle(out, c);
    }
    let mut outcome = outcome_of(out, compiled.as_ref().map_err(String::clone), timeout_secs);
    match diagnostics(cx, root_id, main_rel, usize::MAX) {
        Ok(d) => outcome.diagnostics = d.diagnostics,
        Err(e) => on_line(&status(format!("diagnostics: {e}"))),
    }
    outcome
}

/// What the last compile reported ([`structure::diagnostics`]) and, once it
/// has left a PDF, what there is to say about the compiled paper's widgets:
/// the first `max`, the rest counted in `truncated`. A paper that does not
/// read ([`widgets::read`]) is one error, on the main file's first line.
pub(crate) fn diagnostics(
    cx: &Service,
    root_id: RootId,
    main_rel: &Utf8UnixPath,
    max: usize,
) -> Result<Diagnostics, String> {
    let p = &cx.project(root_id)?;
    let mut d = structure::diagnostics(p, cx.indexes(), main_rel)?;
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
    d.truncated = d.diagnostics.len().saturating_sub(max);
    d.diagnostics.truncate(max);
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
    /// the process exit hook calls this. Only jobs are waited for: an in-app
    /// article or document-structure conversion whose thread has not yet seen
    /// the token when the process exits leaves its converter, in its own
    /// process group, running until the converter's timeout.
    pub fn shutdown(&self) {
        self.exit_token().cancel();
        let jobs = self.jobs();
        let mut reg = jobs.reg();
        let open: Vec<String> = reg
            .jobs
            .iter()
            .filter(|(_, j)| j.outcome.is_none())
            .map(|(id, _)| id.clone())
            .collect();
        let stopped = open.iter().map(|id| reg.stop(id, "cancelled", self.bus()));
        let stopped: Vec<_> = stopped.collect();
        let until = Instant::now() + Duration::from_secs(1);
        while open
            .iter()
            .any(|id| reg.jobs.get(id).is_some_and(|j| j.outcome.is_none()))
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

/// Whether a start may join a job of `main` that began at `started_at`:
/// only when the root's watcher, flushed, saw no change since, and no file
/// of the main's graph was written within 2 s before it (mtime
/// granularity and event latency). Without a watcher, never.
fn joinable(cx: &Service, root_id: RootId, main: &Utf8UnixPath, started_at: SystemTime) -> bool {
    let Some(last_change) = crate::session::last_change(cx, root_id) else {
        return false;
    };
    let Ok(p) = &cx.project(root_id) else {
        return false;
    };
    let floor = started_at - Duration::from_secs(2);
    started_at > last_change
        && structure::graph_rels(p, cx.indexes(), main).is_ok_and(|rels| {
            rels.iter().all(|rel| {
                std::fs::metadata(p.root().join(rel))
                    .and_then(|m| m.modified())
                    .map_or(true, |t| t < floor)
            })
        })
}

/// Start compiling `rel` of `root_id` on behalf of `actor`: joins the
/// slot's running job if it is not cancelled and [`joinable`], else joins
/// the run queued behind it, else queues one, else starts one on a worker
/// thread. Runs the prechecks first (a failed one reports nothing). Refused
/// once Maleficium or its engine was replaced.
pub(crate) fn start(
    cx: &Service,
    root_id: RootId,
    rel: &Utf8UnixPath,
    timeout_secs: u64,
    actor: Actor,
) -> Result<JobStarted, String> {
    if cx.stale().is_some() {
        let restarts = cx.private().is_none() && !cx.has_window();
        let why = if restarts {
            "Maleficium was updated and restarts once its running jobs end: retry in a few seconds"
        } else {
            mfw_project::proc::UPDATED
        };
        return Err(why.to_owned());
    }
    let p = &cx.project(root_id)?;
    let abs = mfw_project::fs::resolve_in(p, rel.as_str())?;
    if !abs.is_file() {
        return Err(format!("not a file: {rel}"));
    }
    let main = mfw_project::fs::rel_to(p.root(), &abs)?;
    let out = outputs::main_outputs(cx.dirs().cache(), &abs)?;
    let prechecks = structure::precompile_checks(p, cx.indexes(), &main).unwrap_or_default();
    let key = SlotKey::Compile(root_id, main.clone());
    let running = {
        let reg = cx.jobs().reg();
        let id = reg.slots.get(&key).and_then(|s| s.running.clone());
        id.and_then(|id| Some((reg.jobs.get(&id)?.started_at, id)))
    };
    let fresh = running
        .filter(|(t, _)| joinable(cx, root_id, &main, *t))
        .map(|(_, id)| id);
    let task = Task::Compile { out, timeout_secs };
    let new = Job::new(key, task, main.clone(), actor, prechecks.clone());
    let (job, joined) = enqueue(cx, fresh, new)?;
    Ok(JobStarted {
        job,
        main_rel: main,
        joined,
        prechecks,
        unsaved: crate::session::unsaved(cx, p),
    })
}

/// Start exporting `main_rel` of `root_id` as `export` on behalf of
/// `actor`: joins the run queued on its destination's slot when it is the
/// same export of the same main, else queues one behind the running export
/// (superseding another queued one), else starts one on a worker thread.
pub(crate) fn start_export(
    cx: &Service,
    root_id: RootId,
    main_rel: &Utf8UnixPath,
    export: Export,
    actor: Actor,
) -> Result<JobStarted, String> {
    let p = &cx.project(root_id)?;
    let key = SlotKey::Export(root_id, export.dest(p)?);
    let task = Task::Export(export);
    let new = Job::new(key, task, main_rel.to_owned(), actor, Vec::new());
    let (job, joined) = enqueue(cx, None, new)?;
    Ok(JobStarted {
        job,
        main_rel: main_rel.to_owned(),
        joined,
        prechecks: Vec::new(),
        unsaved: crate::session::unsaved(cx, p),
    })
}

/// Put `new` in its slot: join the running job when it is `fresh` and not
/// cancelled, else the queued one when it runs the same task of the same main
/// (a queued job of another is superseded), else queue `new` behind the
/// running one, else start it on a worker. Returns the job and whether it was
/// joined. Fails, with the slot as it was, once the session shuts down or when
/// no worker can start.
fn enqueue(cx: &Service, fresh: Option<String>, new: Job) -> Result<(String, bool), String> {
    let key = new.slot.clone();
    let mut reg = cx.jobs().reg();
    // Under the registry's lock: a job is refused here, or `shutdown` finds it.
    if cx.exit_token().is_cancelled() {
        return Err("Maleficium is closing".to_owned());
    }
    let (running, queued) = {
        let slot = reg.slots.entry(key.clone()).or_default();
        (slot.running.clone(), slot.queued.clone())
    };
    let job = |id: &String| reg.jobs.get(id);
    if let Some(r) = running
        .as_ref()
        .filter(|r| fresh.as_ref() == Some(*r) && job(r).is_some_and(|j| !j.cancel.is_cancelled()))
    {
        return Ok((r.clone(), true));
    }
    let mut superseded = None;
    if let Some(q) = queued {
        if job(&q).is_some_and(|j| j.task == new.task && j.main == new.main) {
            return Ok((q, true));
        }
        superseded = reg.stop(&q, "superseded", cx.bus());
        cx.jobs().settled.notify_all();
    }
    let Registry { jobs, slots } = &mut *reg;
    let slot = slots.entry(key.clone()).or_default();
    let id = cx.jobs().next_id();
    if slot.running.is_some() {
        slot.queued = Some(id.clone());
    } else {
        let first = new.run(&id, false);
        let cx = cx.clone();
        std::thread::Builder::new()
            .spawn(move || work(&cx, &key, first))
            .map_err(|e| format!("could not start a thread for {}: {e}", new.main))?;
        slot.running = Some(id.clone());
    }
    jobs.insert(id.clone(), new);
    drop(reg);
    if let Some(entry) = superseded {
        cx.log().add(entry);
    }
    Ok((id, false))
}

/// Run one job to its outcome, streaming its lines to `on_line`.
fn run_task(
    cx: &Service,
    root_id: RootId,
    run: &Run,
    on_line: &mut dyn FnMut(&CompileLine),
) -> JobOutcome {
    let Run {
        cancel, task, main, ..
    } = run;
    match task {
        Task::Compile { out, timeout_secs } => JobOutcome::Compile(locked(
            cx,
            root_id,
            main,
            out,
            cancel,
            *timeout_secs,
            on_line,
        )),
        Task::Export(export) => {
            let r = cx.project(root_id).and_then(|p| {
                let main = &structure::main_of(&p, main)?;
                let (mut b, written) = export.run(&p, cx.engine(), main, cancel)?;
                if outdated(cx, root_id, main, written) {
                    let kind = BundleWarningKind::EarlierCompile;
                    let message = format!("the compiled PDF behind this page is older than the last compile of {main}: the text is from the source as it is now, and the rest may not match it");
                    b.warnings.insert(0, BundleWarning { kind, message });
                }
                Ok(b)
            });
            JobOutcome::Export(ExportOutcome::of(r, cancel.is_cancelled()))
        }
    }
}

/// A slot's worker: runs `first`, then each run queued behind it, until
/// the queue is empty. Each line and outcome is published as it comes, and a
/// run's end is in the log before anyone hears of it.
fn work(cx: &Service, key: &SlotKey, first: Run) {
    let root_id = key.root();
    let mut next = Some(first);
    while let Some(run) = next {
        let mut on_line = |l: &CompileLine| {
            if let Some(j) = cx.jobs().reg().jobs.get_mut(&run.job) {
                j.lines.push(l.text.clone());
                j.progress.note(l.signal.as_ref());
                cx.bus()
                    .publish(&j.event(&run.job, JobUpdate::Line(l.clone())));
            }
        };
        let kind = run.task.log_kind(&run.job, &run.main, &run.prechecks);
        if run.task.kind() == JobKind::Compile {
            cx.log()
                .add(LogEntry::new(run.actor, Some(root_id), kind.clone()));
        }
        let began = Instant::now();
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run_task(cx, root_id, &run, &mut on_line)
        }))
        .unwrap_or_else(|_| run.task.ended(JobStatus::Failed, "worker lost"));
        let actor = if run.queued { Actor::App } else { run.actor };
        let secs = began.elapsed().as_secs_f64();
        cx.log()
            .add(LogEntry::ended(actor, root_id, kind, &outcome, secs));
        let mut reg = cx.jobs().reg();
        reg.finish(&run.job, outcome, cx.bus());
        let queued = reg.slots.get_mut(key).and_then(|s| s.queued.take());
        next = queued.and_then(|id| {
            let j = reg.jobs.get_mut(&id)?;
            j.started_at = SystemTime::now();
            Some(j.run(&id, true))
        });
        if let Some(slot) = reg.slots.get_mut(key) {
            slot.running = next.as_ref().map(|r| r.job.clone());
        }
        cx.jobs().settled.notify_all();
    }
}

/// The compile sequence under the outputs flock of `(root, main)`. Waiting
/// for it is cancellable.
fn locked(
    cx: &Service,
    root_id: RootId,
    main: &Utf8UnixPath,
    out: &MainOutputs,
    cancel: &CancelToken,
    timeout_secs: u64,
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
    let outcome = sequence(cx, root_id, main, out, cancel, timeout_secs, on_line);
    let pdf = out.outdir.join(&out.pdf_name);
    let left = std::fs::metadata(&pdf).and_then(|m| m.modified());
    let key = SlotKey::Compile(root_id, main.to_owned());
    if let Ok(left) = left
        && let Some(slot) = cx.jobs().reg().slots.get_mut(&key)
    {
        slot.left = Some((left, outcome.status == JobStatus::Success));
    }
    crate::session::output_changed(cx, root_id, main, out);
    outcome
}

/// Remove the outputs of `main_rel`, which go with those of every main file in
/// its folder, and tell the clients of each one compiled here. How many files went.
pub(crate) fn clean(
    cx: &Service,
    root_id: RootId,
    main_rel: &Utf8UnixPath,
) -> Result<usize, String> {
    let p = &cx.project(root_id)?;
    let main = structure::main_of(p, main_rel)?;
    let dir = outputs::outputs_of(p, &main)?.dir;
    let removed = outputs::clean_outputs(p, &main)?;
    let mut mains: BTreeSet<_> = cx
        .jobs()
        .reg()
        .slots
        .keys()
        .filter_map(|key| match key {
            SlotKey::Compile(root, m) if *root == root_id => Some(m.clone()),
            _ => None,
        })
        .filter(|m| m.parent() == main.parent())
        .collect();
    mains.insert(main);
    for main in mains {
        let file = dir.join(main.file_name().unwrap_or_default());
        let out = outputs::main_outputs(cx.dirs().cache(), &file)?;
        crate::session::output_changed(cx, root_id, &main, &out);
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
        let j = reg.jobs.get(job).ok_or_else(|| jobs.unknown(job))?;
        let left = until.saturating_duration_since(Instant::now());
        if j.outcome.is_some() || left.is_zero() {
            return Ok(j.record(tail));
        }
        reg = jobs
            .settled
            .wait_timeout(reg, left)
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
}

/// How this session's last compile of `main_rel` ended; `None` before one has.
pub(crate) fn last_outcome(
    cx: &Service,
    root_id: RootId,
    main_rel: &Utf8UnixPath,
) -> Result<Option<CompileOutcome>, String> {
    let main = structure::main_of(&cx.project(root_id)?, main_rel)?;
    let reg = cx.jobs().reg();
    let slot = reg.slots.get(&SlotKey::Compile(root_id, main));
    let last = slot.and_then(|s| reg.jobs.get(s.last.as_ref()?));
    Ok(match last.and_then(|j| j.outcome.as_ref()) {
        Some(JobOutcome::Compile(o)) => Some(o.clone()),
        _ => None,
    })
}

/// Whether the pdf an export read, last written at `written`, is older than
/// this session's last compile of `main` (canonical) that ran: that compile
/// left a newer one, or left this one and did not succeed.
pub(crate) fn outdated(
    cx: &Service,
    root_id: RootId,
    main: &Utf8UnixPath,
    written: Option<SystemTime>,
) -> bool {
    let reg = cx.jobs().reg();
    let slot = reg.slots.get(&SlotKey::Compile(root_id, main.to_owned()));
    slot.and_then(|s| s.left)
        .zip(written)
        .is_some_and(|((left, succeeded), written)| {
            written < left || (written == left && !succeeded)
        })
}

/// Cancel a job, for every caller polling it: the worker kills the
/// running engine or converter and spawns nothing after. A settled job has
/// "nothing to cancel".
pub(crate) fn cancel(cx: &Service, job: &str) -> Result<(), String> {
    let jobs = cx.jobs();
    let mut reg = jobs.reg();
    let found = reg.jobs.get(job).ok_or_else(|| jobs.unknown(job))?;
    if found.outcome.is_some() {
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

/// Diagnostics [`output_info`] reports; the rest are counted.
const MAX_DIAGNOSTICS: usize = 100;

/// How a compile ended.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LastCompile {
    /// Never [`JobStatus::Running`].
    pub status: JobStatus,
    /// Why it left no pdf; `None` on success.
    pub failure: Option<CompileFailure>,
    /// The failure (or cancel) in a sentence; empty on success.
    pub message: String,
}

/// What the last compile of one main file left.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OutputInfo {
    /// `None` when no compile has left a pdf.
    pub stamp: Option<OutputStamp>,
    /// Whether a previous compile left a pdf.
    pub fresh: bool,
    /// The pdf's absolute path, when there is one.
    pub pdf_path: Option<String>,
    pub diagnostics: Diagnostics,
    /// How this session's last compile ended.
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
    let pdf = o.outdir.join(&o.pdf_name);
    Ok(OutputInfo {
        fresh: stamp.is_some(),
        pdf_path: stamp
            .is_some()
            .then(|| mfw_project::fs::path_text(&pdf).map(str::to_string))
            .transpose()?,
        stamp,
        diagnostics: diagnostics(cx, root_id, main_rel, MAX_DIAGNOSTICS)?,
        last: last_outcome(cx, root_id, main_rel)?.map(|o| LastCompile {
            status: o.status,
            failure: o.failure,
            message: o.message,
        }),
        log: log_lines
            .filter(|_| outputs::log_file(&o.outdir, &o.main_file).is_file())
            .map(|n| outputs::log_tail(p, main_rel, n))
            .transpose()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{ExportPdfParams, Request, Response};
    use crate::{Attached, ClientKind, ServiceConfig};
    use mfw_papers::bundle::{BundleDest, BundleProfile};

    impl JobRecord {
        /// The outcome's status, or [`JobStatus::Running`].
        fn status(&self) -> JobStatus {
            self.outcome
                .as_ref()
                .map_or(JobStatus::Running, JobOutcome::status)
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
    fn progress_follows_the_phase_and_counts_downloads() {
        let mut p = Progress::default();
        for line in [
            "note: downloading article.cls",
            "note: downloading size10.clo",
            "warning: failed to download \"x.sty\"; please check your network connection",
            "note: Running TeX ...",
            "plain text with no signal",
        ] {
            p.note(mfw_structure::line_signal(line).as_ref());
        }
        assert_eq!(p.phase, Some(CompilePhase::Tex));
        assert_eq!((p.fetched, p.fetch_failed), (2, 1));
    }

    #[test]
    fn start_rejects_outside_root() {
        let cx = &Service::new(ServiceConfig::scratch());
        let dir = crate::testing::folder("job");
        let id = cx.roots().open(&dir.to_string_lossy()).unwrap();
        let unknown = "0".repeat(32).parse().unwrap();
        assert!(start(cx, unknown, Utf8UnixPath::new("main.tex"), 5, Actor::User).is_err());
        for bad in mfw_project::test_scratch::escapes() {
            assert!(
                start(cx, id, Utf8UnixPath::new(bad), 5, Actor::User).is_err(),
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
        let r = outcome_of(&o, Ok(&compiled(Ending::Success)), 120);
        let pdf = std::path::Path::new("/tmp/paper")
            .join("out")
            .join("main.pdf");
        assert_eq!(r.pdf_path, Some(pdf.to_string_lossy().into_owned()));
        assert!(r.failure.is_none() && r.message.is_empty());
        let r = outcome_of(&o, Ok(&compiled(Ending::TimedOut)), 120);
        assert!(r.pdf_path.is_none());
        assert_eq!(r.failure, Some(CompileFailure::EngineError));
        assert!(r.message.contains("120s"));
        let r = outcome_of(&o, Ok(&compiled(Ending::Cancelled)), 120);
        assert_eq!(
            (r.status, r.failure),
            (JobStatus::Cancelled, Some(CompileFailure::Cancelled))
        );
        assert_eq!(r.message, "compile cancelled");
        let r = outcome_of(&o, Err(String::from("no engine")), 120);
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
        let refused = start(cx, id, Utf8UnixPath::new("main.tex"), 5, Actor::User);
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
    fn run(cx: &Service, id: RootId, timeout_secs: u64) -> JobStarted {
        start(
            cx,
            id,
            Utf8UnixPath::new("main.tex"),
            timeout_secs,
            Actor::User,
        )
        .unwrap()
    }

    /// Compiles `main.tex` of `id` to the end.
    fn compile(cx: &Service, id: RootId) -> JobRecord {
        poll(cx, &run(cx, id, 60).job, 30_000, 50).unwrap()
    }

    /// A project of one main file whose engine runs play `script`.
    fn scripted(cx: &Service, name: &str, script: &str) -> RootId {
        let dir = crate::testing::folder(&format!("scripted-{name}"));
        std::fs::write(dir.join("main.tex"), "x").unwrap();
        std::fs::write(dir.join("fake-engine.jsonl"), script).unwrap();
        cx.roots().open(&dir.to_string_lossy()).unwrap()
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

    /// A widget's diagnostic is on the line its macro ends on, in the file it
    /// is in; without a position, on the main file's first line.
    #[test]
    fn a_widgets_diagnostic_is_on_its_line_and_the_rest_are_counted() {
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
        let cut = diagnostics(cx, id, Utf8UnixPath::new("main.tex"), 2).unwrap();
        assert_eq!((cut.diagnostics.len(), cut.truncated), (2, 1));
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
        assert!(!none.fresh && !none.diagnostics.compiled && none.last.is_none());
        assert_eq!((none.stamp, none.pdf_path, none.log), (None, None, None));
        let compiled = compile(cx, id).compiled();
        let info = output_info(cx, id, main, Some(2)).unwrap();
        assert!(info.fresh && info.diagnostics.compiled);
        assert_eq!(info.last.unwrap().status, JobStatus::Success);
        assert_eq!(info.stamp.unwrap().bytes, 6);
        assert_eq!(info.log.as_deref(), Some("b\nc"));
        assert_eq!(info.pdf_path, compiled.pdf_path);
        assert!(output_info(cx, id, Utf8UnixPath::new("../escape.tex"), None).is_err());
    }

    const HANG: &str = r#"{"compile": [{"out": "started"}, {"hang": "pipes-open"}]}"#;

    #[test]
    fn engine_lines_reach_the_job_and_subscribers_while_it_runs() {
        let cx = &Service::new(ServiceConfig::scratch());
        let events = cx.attach(ClientKind::Window, "window").subscribe();
        let id = scripted(
            cx,
            "stream",
            r#"{"compile": [{"out": "first"}, {"err": "second"}, {"sleep_ms": 1500}, {"write": {"path": "{outdir}/main.pdf", "text": "%PDF"}}]}"#,
        );
        let job = run(cx, id, 60).job;
        let live = poll_until(cx, &job, |r| {
            // Two pipes, so in either order.
            ["first", "second"]
                .iter()
                .all(|&l| r.lines.iter().any(|have| have == l))
        });
        assert_eq!(live.status(), JobStatus::Running, "{live:?}");
        let rec = poll_until(cx, &job, |_| false).compiled();
        assert!(rec.failure.is_none() && rec.pdf_path.is_some(), "{rec:?}");
        let last = last_outcome(cx, id, Utf8UnixPath::new("main.tex")).unwrap();
        assert_eq!(last.as_ref(), Some(&rec), "the last run's outcome is kept");
        let heard: Vec<JobUpdate> = events
            .try_iter()
            .filter(|event| matches!(event, SessionEvent::Job { .. }))
            .map(|event| {
                let SessionEvent::Job {
                    job: j,
                    kind,
                    main,
                    update,
                    ..
                } = event
                else {
                    panic!("not of the job: {event:?}");
                };
                assert_eq!(
                    (j.as_str(), kind, main.as_str()),
                    (job.as_str(), JobKind::Compile, "main.tex")
                );
                update
            })
            .collect();
        let lines: Vec<&str> = heard
            .iter()
            .filter_map(|u| match u {
                JobUpdate::Line(l) => Some(l.text.as_str()),
                JobUpdate::Done(_) => None,
            })
            .collect();
        assert!(
            lines.contains(&"first") && lines.contains(&"second"),
            "{lines:?}"
        );
        assert!(
            matches!(heard.last(), Some(JobUpdate::Done(JobOutcome::Compile(o))) if *o == rec),
            "the outcome comes last: {heard:?}"
        );
    }

    #[test]
    fn a_failed_engine_reports_its_stderr_or_its_silence() {
        let cx = &Service::new(ServiceConfig::scratch());
        let id = scripted(
            cx,
            "failed",
            concat!(
                r#"{"compile": [{"err": "error: main.tex:1: Undefined control sequence"}, {"exit": 1}]}"#,
                "\n",
                r#"{"compile": [{"exit": 3}]}"#,
            ),
        );
        for message in [
            "bundled tectonic failed: error: main.tex:1: Undefined control sequence",
            "bundled tectonic failed: the engine exited with code 3 and printed nothing",
        ] {
            let rec = compile(cx, id).compiled();
            assert_eq!(rec.failure, Some(CompileFailure::EngineError));
            assert_eq!(rec.message, message);
        }
    }

    /// The deadline runs from the spawn: an engine that hangs with its
    /// output open still times out.
    #[test]
    fn an_engine_hanging_with_its_output_open_times_out() {
        let cx = &Service::new(ServiceConfig::scratch());
        let id = scripted(cx, "hang", HANG);
        let t0 = std::time::Instant::now();
        let job = run(cx, id, 1).job;
        let rec = poll_until(cx, &job, |_| false);
        assert_eq!(rec.status(), JobStatus::TimedOut, "{rec:?}");
        assert!(
            t0.elapsed() < std::time::Duration::from_secs(5),
            "{:?}",
            t0.elapsed()
        );
    }

    #[test]
    fn a_cancel_mid_run_kills_the_engine() {
        let cx = &Service::new(ServiceConfig::scratch());
        let id = scripted(cx, "cancel", HANG);
        let t0 = std::time::Instant::now();
        let job = run(cx, id, 60).job;
        poll_until(cx, &job, |r| r.lines.iter().any(|l| l == "started"));
        cancel(cx, &job).unwrap();
        let rec = poll_until(cx, &job, |_| false).compiled();
        assert_eq!(rec.status, JobStatus::Cancelled, "{rec:?}");
        assert_eq!(rec.failure, Some(CompileFailure::Cancelled));
        assert_eq!(rec.message, "compile cancelled");
        assert!(
            t0.elapsed() < std::time::Duration::from_secs(10),
            "{:?}",
            t0.elapsed()
        );
        assert_eq!(cancel(cx, &job).unwrap_err(), "nothing to cancel");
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

    /// A project of one main file written long before any job, so no graph
    /// file is within 2 s of one; its engine runs exit 0.
    fn settled(cx: &Service, name: &str) -> (RootId, std::path::PathBuf) {
        let id = scripted(cx, name, r#"{"compile": [{"exit": 0}]}"#);
        let root = cx.roots().get(id).unwrap();
        std::fs::File::options()
            .write(true)
            .open(root.join("main.tex"))
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(60))
            .unwrap();
        (id, root)
    }

    /// A start's prechecks see what a client wrote right before it, which the
    /// project's watcher has not told of yet.
    #[test]
    fn prechecks_see_the_files_as_just_written() {
        let cx = &Service::new(ServiceConfig::scratch());
        let (id, root) = settled(cx, "just-written");
        let text = "\\usepackage{maleficium-interactive}";
        std::fs::write(root.join("main.tex"), text).unwrap();
        // The listing of a bundle without the package.
        let cache = mfw_project::engine::cache_dir(cx.dirs());
        let listing = cache.file_name().unwrap().to_str().unwrap();
        let data = cache.join("bundles/data");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join(format!("{listing}.index")), "article.cls 0 1\n").unwrap();

        let by = &cx.attach(ClientKind::Window, "test");
        let call = |op: &str, mut params: serde_json::Value| {
            params["rootId"] = serde_json::json!(id);
            crate::testing::call(by, op, params)
        };
        call("fileStat", serde_json::json!({"rel": "main.tex"}));
        crate::session::last_change(cx, id).expect("it is watched");
        let missing = || match call("compileStart", serde_json::json!({})) {
            Response::CompileStart(started) => started.prechecks.len(),
            other => panic!("{other:?}"),
        };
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
    }

    /// One slot per main: with a watcher and nothing changed, a second
    /// start joins the running job; after an edit, or once it is cancelled,
    /// it queues one run, which later starts join; without a watcher it
    /// always queues. A client's compile holds its project, one remembered by
    /// an earlier session too, so another client's compile joins it. Two
    /// services on one root take turns on the outputs flock.
    #[test]
    fn starts_join_or_queue_and_services_take_turns() {
        let cx = &Service::new(ServiceConfig::scratch());
        let (id, root) = settled(cx, "join");
        let lock = hold_lock(cx, id);
        let e = run(cx, id, 60);
        let f = run(cx, id, 60);
        assert!(!f.joined && f.job != e.job, "no watcher: {f:?}");
        drop(lock);
        assert_eq!(compile_status(cx, &f.job), JobStatus::Success);

        let cx = &Service::new(cx.0.config.clone());
        // The system may tell late of what was written before the watch began.
        // A change after that is told last, so nothing is new once it is heard.
        let first = cx.attach(ClientKind::Window, "test");
        let events = first.subscribe();
        let stat = serde_json::json!({"rootId": id, "rel": "main.tex"});
        crate::testing::call(&first, "fileStat", stat);
        std::fs::write(root.join("last.txt"), "x").unwrap();
        let is_last = |event| {
            matches!(event, SessionEvent::FilesChanged { changes, .. }
                if changes.iter().any(|c| c.rel == "last.txt"))
        };
        while !is_last(events.recv_timeout(Duration::from_secs(20)).unwrap()) {}
        crate::session::last_change(cx, id).expect("it is watched");
        drop(first);

        let clients = [ClientKind::Agent, ClientKind::Window].map(|kind| cx.attach(kind, "test"));
        let lock = hold_lock(cx, id);
        let [a, b] = [0, 1].map(|n: usize| {
            let start = serde_json::json!({"op": "compileStart", "params": {"rootId": id}});
            match clients[n].call(serde_json::from_value(start).unwrap()) {
                Ok(Response::CompileStart(started)) => started,
                other => panic!("{other:?}"),
            }
        });
        let info = crate::session::info(cx).unwrap();
        let held: Vec<_> = clients.iter().map(Attached::id).collect();
        assert_eq!(info.projects[0].clients, held);
        assert!(!a.joined, "{a:?}");
        assert!(b.joined && b.job == a.job, "nothing changed: {b:?}");
        std::fs::write(root.join("main.tex"), "y").unwrap();
        let c = run(cx, id, 60);
        assert!(!c.joined && c.job != a.job, "edited since a started: {c:?}");
        let d = run(cx, id, 60);
        assert!(
            d.joined && d.job == c.job,
            "the queued run takes later starts: {d:?}"
        );
        drop(lock);
        assert_eq!(compile_status(cx, &c.job), JobStatus::Success);
        assert_eq!(runs(&root, "compile"), 4, "e, f, a, then the queued c");

        let (cancelled, _) = settled(cx, "join-cancelled");
        crate::session::hold(cx, &cx.project(cancelled).unwrap(), clients[0].id(), true);
        let lock = hold_lock(cx, cancelled);
        let g = run(cx, cancelled, 60);
        cancel(cx, &g.job).unwrap();
        let h = run(cx, cancelled, 60);
        assert!(!h.joined && h.job != g.job, "g was cancelled: {h:?}");
        drop(lock);
        assert_eq!(compile_status(cx, &h.job), JobStatus::Success);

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
        let root = cx.roots().get(id).unwrap();
        other.roots().open(&root.to_string_lossy()).unwrap();
        let first = run(cx, id, 60).job;
        poll_until(cx, &first, |r| r.lines.iter().any(|l| l == "started"));
        let second = run(other, id, 60).job;
        let waiting = poll_until(other, &second, |r| {
            r.lines
                .iter()
                .any(|l| l.starts_with("waiting for another compile"))
        });
        assert_eq!(waiting.status(), JobStatus::Running, "{waiting:?}");
        assert_eq!(
            runs(&root, "compile"),
            1,
            "the second service waits its turn"
        );
        cancel(cx, &first).unwrap();
        assert_eq!(compile_status(other, &second), JobStatus::Success);
        assert_eq!(runs(&root, "compile"), 2);
    }

    /// How `job` ended, waiting for it.
    fn compile_status(cx: &Service, job: &str) -> JobStatus {
        poll(cx, job, 30_000, 50).unwrap().status()
    }

    /// Bundle and preview exports run as jobs in one slot per destination: a
    /// second start queues behind the running export and a third joins the
    /// queued one running the same export, another export supersedes the
    /// queued one, and a cancel stops a queued job at once and a running one
    /// through its conversion. An export reads the compiled outputs under the
    /// outputs flock, waiting (cancellably) for a compile holding it, and
    /// converts without it. An export of a pdf older than the last
    /// compile says so, and one of a pdf the engine is still writing, or was
    /// stopped in, is refused.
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
        let root = cx.roots().get(id).unwrap();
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
        let events = cx.attach(ClientKind::Window, "window").subscribe();
        let done = exported(&start(bundle()).job);
        assert_eq!(done.status, JobStatus::Success, "{done:?}");
        // Its outcome reaches subscribers under the main it exports.
        let Some(SessionEvent::Job {
            kind, main, update, ..
        }) = events
            .try_iter()
            .filter(|event| matches!(event, SessionEvent::Job { .. }))
            .last()
        else {
            panic!("no job event");
        };
        assert_eq!((kind, main.as_str()), (JobKind::Bundle, "main.tex"));
        assert!(matches!(update, JobUpdate::Done(JobOutcome::Export(ref o)) if *o == done));
        assert!(std::path::Path::new(&done.exported.unwrap().path).is_file());
        let preview = exported(&start(Export::Preview { open: false }).job);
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
                Response::ExportPdf(pdf) => Ok(pdf),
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
            for page in [folder(), bundle(), Export::Preview { open: false }] {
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
            assert_eq!(rec.status(), JobStatus::Running, "{start}: {rec:?}");
        };
        expect(false, "no compile yet");
        play(good, 0);
        assert_eq!(compile(cx, id).status(), JobStatus::Success);
        expect(false, "succeeded");
        play(fails, 0);
        assert_eq!(compile(cx, id).status(), JobStatus::Failed);
        expect(true, "failed");
        std::fs::write(&pdf, "%PDF other%%EOF").unwrap();
        expect(false, "another process compiled after the failure");
        play(HANG, 0);
        let job = run(cx, id, 60).job;
        line(&job, "started");
        cancel(cx, &job).unwrap();
        assert_eq!(compile_status(cx, &job), JobStatus::Cancelled);
        expect(true, "cancelled while it ran");
        // The engine is in the middle of the pdf, then stopped there: the
        // earlier export stays. One it has written whole exports while it runs.
        let writes = |step: &str| {
            let write = serde_json::json!({"path": "{outdir}/main.pdf", "text": "%PDF next%%EOF"});
            serde_json::json!({"compile": [{step: write}, {"out": "started"}, {"hang": "pipes-open"}]})
                .to_string()
        };
        let copied = |file: &str| std::fs::read(out.join(file)).unwrap();
        for (step, holds) in [
            ("write_partial", "%PDF other%%EOF"),
            ("write", "%PDF next%%EOF"),
        ] {
            play(&writes(step), 0);
            let job = run(cx, id, 60).job;
            line(&job, "started");
            let refused = || export_pdf().is_err_and(|e| e.contains("main.tex is not whole"));
            let partial = step == "write_partial";
            assert_eq!(refused(), partial, "{step}, running");
            cancel(cx, &job).unwrap();
            assert_eq!(compile_status(cx, &job), JobStatus::Cancelled);
            assert_eq!(refused(), partial, "{step}, stopped");
            for page in [folder(), bundle()] {
                let done = exported(&start(page).job);
                let refused = done.message.contains("main.tex is not whole");
                assert_eq!(refused, partial, "{step}: {done:?}");
                assert_eq!(done.exported.is_none(), partial, "{step}");
            }
            for file in ["job.pdf", "job/paper.pdf"] {
                assert_eq!(copied(file), holds.as_bytes(), "{step}: {file}");
            }
        }
        play(good, 0);
        assert_eq!(compile(cx, id).status(), JobStatus::Success);
        // One cancelled while another process's compile holds the lock never ran.
        let lock = hold_lock(cx, id);
        let job = run(cx, id, 60).job;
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
        assert_eq!(compile(cx, id).status(), JobStatus::Success);
        std::fs::rename(root.join("main.tex"), root.join("renamed.tex")).unwrap();
        assert_eq!(poll(cx, &slow, 0, 0).unwrap().status(), JobStatus::Running);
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

        // One preview slot per project: a preview of another main does not
        // join the queued preview of this one, it replaces it.
        let preview = || Export::Preview { open: false };
        let running = start(preview());
        let queued = start(preview());
        let other = start_export(
            cx,
            id,
            Utf8UnixPath::new("other.tex"),
            preview(),
            Actor::User,
        )
        .unwrap();
        assert!(!other.joined && other.job != queued.job, "{other:?}");
        let superseded = exported(&queued.job);
        assert_eq!(superseded.status, JobStatus::Cancelled);
        assert_eq!(superseded.message, "export superseded");
        // The slot keeps only its last finished job: `other`, as there is no
        // other.tex.
        cancel(cx, &running.job).unwrap();
        assert_eq!(exported(&other.job).status, JobStatus::Failed);
    }
}
