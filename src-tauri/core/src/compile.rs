//! Compile and export jobs against explicit session roots: one slot per
//! `(root, main)` runs the one compile sequence on a worker thread, under
//! the outputs flock, and one slot per `(root, dest)` runs bundle exports
//! and browser previews, which take the flock only to read the compiled
//! outputs. Each slot has at most one run queued behind it. A
//! compile start joins the running job only when nothing changed since it
//! began; jobs are polled or cancelled by id.

use crate::Core;
use serde::Serialize;
use ts_rs::TS;
use typed_path::{Utf8UnixPath, Utf8UnixPathBuf};

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use maleficium_structure::{
    CompilePhase, Diagnostic, FetchOutcome, Finding, LineSignal, MissingDependency, MissingReason,
};

use maleficium_events::{Actor, BusEvent, CompileFailure, CompileLine};

use super::engine;
use crate::bundle::{BundleExported, Export};
use crate::papers::{self, PapersNotes, Pass, Rerun};
use crate::proc::CancelToken;
use crate::session::{Bus, JobKind, JobUpdate, SessionEvent};

/// One compile timeout for every adapter: the MCP job service and the CLI
/// export both give the engine this long before killing it.
pub const COMPILE_TIMEOUT_SECS: u64 = 120;

/// The longest a [`poll`] waits for a running job to finish.
pub const MAX_POLL_WAIT_MS: u64 = 60_000;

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

impl JobStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            JobStatus::Running => "running",
            JobStatus::Success => "success",
            JobStatus::Failed => "failed",
            JobStatus::TimedOut => "timed-out",
            JobStatus::Cancelled => "cancelled",
        }
    }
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
    /// The structure and papers diagnostics read after the compile.
    pub diagnostics: Vec<Diagnostic>,
    /// The pdf's absolute path, on success.
    pub pdf_path: Option<String>,
    pub papers: PapersNotes,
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
            papers: PapersNotes::default(),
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

    pub fn message(&self) -> &str {
        match self {
            JobOutcome::Compile(o) => &o.message,
            JobOutcome::Export(o) => &o.message,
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

impl JobRecord {
    /// The outcome's status, or [`JobStatus::Running`].
    pub fn status(&self) -> JobStatus {
        self.outcome
            .as_ref()
            .map_or(JobStatus::Running, JobOutcome::status)
    }
}

/// How far a job got: the latest phase its lines signalled, and the TeX
/// support files it downloaded on the way.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, schemars::JsonSchema, TS)]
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
    pub fn note(&mut self, signal: Option<&LineSignal>) {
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

/// What a start answers: the job to poll (a new one, or the one it
/// joined) and the prechecks' findings, which inform and never block.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct JobStarted {
    pub job: String,
    pub joined: bool,
    pub prechecks: Vec<Finding>,
}

/// A slot: a compile's session root and main file (root-relative), or an
/// export's session root and absolute destination.
#[derive(Clone, PartialEq, Eq, Hash)]
enum SlotKey {
    Compile(String, Utf8UnixPathBuf),
    Export(String, std::path::PathBuf),
}

impl SlotKey {
    fn root(&self) -> &str {
        match self {
            SlotKey::Compile(root, _) | SlotKey::Export(root, _) => root,
        }
    }
}

/// What a job runs.
#[derive(Clone, PartialEq)]
enum Task {
    Compile {
        out: super::MainOutputs,
        timeout_secs: u64,
    },
    Export(Export),
}

impl Task {
    fn kind(&self) -> JobKind {
        match self {
            Task::Compile { .. } => JobKind::Compile,
            Task::Export(Export::Bundle { .. }) => JobKind::Bundle,
            Task::Export(Export::Preview { .. }) => JobKind::Preview,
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
}

struct Job {
    slot: SlotKey,
    task: Task,
    /// The main file it compiles or exports (root-relative).
    main: Utf8UnixPathBuf,
    actor: Actor,
    /// Fired by cancel: the running engine, poster or convert child is
    /// killed, and no later run spawns.
    cancel: CancelToken,
    /// When the job was started (queued: when it left the queue).
    started_at: SystemTime,
    lines: Vec<String>,
    progress: Progress,
    outcome: Option<JobOutcome>,
}

impl Job {
    fn new(slot: SlotKey, task: Task, main: Utf8UnixPathBuf, actor: Actor) -> Self {
        Self {
            slot,
            task,
            main,
            actor,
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

    /// What a worker runs for job `id`.
    fn run(&self, id: &str) -> Run {
        Run {
            job: id.to_string(),
            cancel: self.cancel.clone(),
            task: self.task.clone(),
            main: self.main.clone(),
            actor: self.actor,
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
/// and the last finished one (the only finished job kept).
#[derive(Default)]
struct Slot {
    running: Option<String>,
    queued: Option<String>,
    last: Option<String>,
}

#[derive(Default)]
struct Registry {
    jobs: HashMap<String, Job>,
    slots: HashMap<SlotKey, Slot>,
}

impl Registry {
    fn job(&mut self, id: &str) -> Result<&mut Job, String> {
        self.jobs
            .get_mut(id)
            .ok_or_else(|| format!("unknown job: {id}"))
    }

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
    /// cancelled for `why`.
    fn stop(&mut self, id: &str, why: &str, bus: &Bus) {
        let Some(job) = self.jobs.get(id) else {
            return;
        };
        job.cancel.cancel();
        if self.slots.get(&job.slot).and_then(|s| s.queued.as_deref()) == Some(id) {
            let outcome = job.task.ended(JobStatus::Cancelled, why);
            self.finish(id, outcome, bus);
        }
    }
}

/// Jobs by id and slot. `settled` wakes polls when a job finishes.
#[derive(Default)]
pub(crate) struct Jobs {
    reg: Mutex<Registry>,
    settled: Condvar,
    next: AtomicU64,
}

impl Jobs {
    /// The registry, locked; a poisoned lock still holds it.
    fn reg(&self) -> MutexGuard<'_, Registry> {
        self.reg.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn next_id(&self) -> String {
        format!("job-{}", self.next.fetch_add(1, Ordering::Relaxed) + 1)
    }
}

/// The one sentence for a package or class the pinned bundle does not carry:
/// the project folder is the only place it can come from.
pub(crate) fn missing_package_text(file: &str) -> String {
    format!(
        "{file} is not in the TeX bundle: add it to your project folder next to your main file."
    )
}

/// The failure message: the first 500 bytes of the last run's stderr, or
/// the flow's own account when it stopped before spawning. A missing
/// external tool is named instead: the engine's own "No such file or
/// directory" reads as if the engine itself were missing.
pub fn failure_text(c: &engine::Compiled) -> String {
    if let Some(MissingDependency {
        file: Some(tool),
        reason: MissingReason::ExternalTool,
    }) = &c.missing
    {
        return if tool == "biber" {
            String::from(
                "biber is not installed: this document's biblatex uses the biber backend. \
                 Install biber, or load biblatex with \\usepackage[backend=bibtex]{biblatex}, \
                 which compiles from the bundle alone",
            )
        } else {
            format!(
                "{tool} is not installed: the engine runs it to finish this document. Install {tool} and compile again"
            )
        };
    }
    if let Some(MissingDependency {
        file: Some(file),
        reason: MissingReason::NotInBundle,
    }) = &c.missing
        && (file.ends_with(".sty") || file.ends_with(".cls"))
    {
        return missing_package_text(file);
    }
    if c.lines.is_empty() {
        return String::from("no TeX support files are cached yet and there is no network");
    }
    let tail = c
        .lines
        .iter()
        .filter(|l| l.stream == maleficium_events::CompileStream::Stderr)
        .map(|l| l.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let mut end = 500.min(tail.len());
    while !tail.is_char_boundary(end) {
        end -= 1;
    }
    format!("bundled tectonic failed: {}", &tail[..end])
}

/// A status line of the compile's own (not the engine's).
fn status(text: String) -> CompileLine {
    CompileLine {
        stream: maleficium_events::CompileStream::Status,
        text,
        signal: None,
    }
}

/// A compile that never spawned: a cancel in a poster phase (or before the
/// first run) ends here instead of in the engine.
fn cancelled_compile() -> engine::Compiled {
    engine::Compiled {
        status: JobStatus::Cancelled,
        lines: Vec::new(),
        missing: None,
    }
}

/// Keep the engine log one compile wrote.
fn settle(out: &super::MainOutputs, c: &engine::Compiled) {
    super::write_engine_log(&super::log_file(&out.outdir, &out.main_file), &c.texts());
}

/// The outcome of the engine's last run, before diagnostics and notes: the
/// pdf on success, otherwise why there is none.
fn outcome_of(
    out: &super::MainOutputs,
    compiled: Result<&engine::Compiled, String>,
    timeout_secs: u64,
) -> CompileOutcome {
    let c = match compiled {
        Ok(c) => c,
        Err(message) => return CompileOutcome::failed(CompileFailure::SpawnFailed, message),
    };
    let (failure, message) = match c.status {
        JobStatus::Success => (None, String::new()),
        JobStatus::Failed if c.missing.is_some() => {
            (Some(CompileFailure::MissingDependency), failure_text(c))
        }
        JobStatus::Failed => (Some(CompileFailure::EngineError), failure_text(c)),
        JobStatus::TimedOut => (
            Some(CompileFailure::EngineError),
            format!("compile timed out after {timeout_secs}s (engine produced no exit — killed)"),
        ),
        JobStatus::Cancelled | JobStatus::Running => (
            Some(CompileFailure::Cancelled),
            String::from("compile cancelled"),
        ),
    };
    CompileOutcome {
        status: match c.status {
            JobStatus::Running => JobStatus::Cancelled,
            s => s,
        },
        failure,
        message,
        missing: c.missing.clone(),
        diagnostics: Vec::new(),
        pdf_path: (c.status == JobStatus::Success).then(|| {
            out.outdir
                .join(&out.pdf_name)
                .to_string_lossy()
                .into_owned()
        }),
        papers: PapersNotes::default(),
    }
}

/// The one compile sequence: posters before the first engine run, the
/// engine, posters again after a success and at most one rerun when they
/// changed what the pdf shows, the engine log kept, the papers' notes after
/// a final success, and diagnostics after every compile. A cancel stops it
/// at the next step and spawns nothing after; papers calls never fail it.
fn sequence(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    out: &super::MainOutputs,
    cancel: &CancelToken,
    timeout_secs: u64,
    on_line: &mut dyn FnMut(&CompileLine),
) -> CompileOutcome {
    let off = || cancel.is_cancelled();
    let engine = |on_line: &mut dyn FnMut(&CompileLine)| {
        engine::compile(out, cx.dirs(), cx.engine(), cancel, timeout_secs, on_line)
    };
    if !off() {
        papers::prepare(cx, root_id, main_rel, Pass::BeforeFirst, cancel, &mut |t| {
            on_line(&status(t))
        });
    }
    let mut compiled = if off() {
        Ok(cancelled_compile())
    } else {
        engine(on_line)
    };
    let mut no_posters = Vec::new();
    if matches!(&compiled, Ok(c) if c.status == JobStatus::Success) && !off() {
        let p = papers::prepare(
            cx,
            root_id,
            main_rel,
            Pass::AfterSuccess,
            cancel,
            &mut |t| on_line(&status(t)),
        );
        no_posters = p.no_posters;
        if p.rerun == Rerun::Yes && !off() {
            compiled = engine(on_line);
        }
    }
    if off() {
        compiled = Ok(cancelled_compile());
    }
    if let Ok(c) = &compiled {
        settle(out, c);
    }
    let mut outcome = outcome_of(out, compiled.as_ref().map_err(String::clone), timeout_secs);
    // One read of the paper for its notes and its diagnostics. One that does
    // not read has no notes, and the widget list reports why.
    let paper = crate::widgets::read(cx, root_id, main_rel).ok();
    if outcome.status == JobStatus::Success {
        outcome.papers = PapersNotes {
            approvals: paper
                .as_ref()
                .map(|p| papers::finished(cx, root_id, main_rel, p, &mut |t| on_line(&status(t))))
                .unwrap_or_default(),
        };
    }
    match crate::structure::diagnostics(cx, root_id, main_rel, usize::MAX, paper.as_ref()) {
        Ok(d) => outcome.diagnostics = d.diagnostics,
        Err(e) => on_line(&status(format!("diagnostics: {e}"))),
    }
    // The widgets the last poster pass left with a placeholder warn.
    match crate::structure::placed(cx, root_id, main_rel, paper.as_ref(), no_posters) {
        Ok(d) => outcome.diagnostics.extend(d),
        Err(e) => on_line(&status(format!("diagnostics: {e}"))),
    }
    outcome
}

/// Fire the exit token (conversions outside jobs stop), cancel every
/// unfinished job and give the workers a second to kill their children:
/// the process exit hook calls this. Only jobs are waited for: an in-app
/// article or document-structure conversion whose thread has not yet seen
/// the token when the process exits leaves its converter, in its own
/// process group, running until the converter's timeout.
pub fn shutdown(cx: &Core) {
    cx.exit_token().cancel();
    let jobs = cx.jobs();
    let mut reg = jobs.reg();
    let open: Vec<String> = reg
        .jobs
        .iter()
        .filter(|(_, j)| j.outcome.is_none())
        .map(|(id, _)| id.clone())
        .collect();
    for id in &open {
        reg.stop(id, "cancelled", cx.bus());
    }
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
}

/// Whether a start may join a job of `main` that began at `started_at`:
/// only when the root's watcher, flushed, saw no change since, and no file
/// of the main's graph was written within 2 s before it (mtime
/// granularity and event latency). Without a watcher, never.
fn joinable(cx: &Core, root_id: &str, main: &Utf8UnixPath, started_at: SystemTime) -> bool {
    let Some(last_change) = crate::watch::flush(cx, root_id) else {
        return false;
    };
    let Ok(root) = crate::fs::session_root(cx, root_id) else {
        return false;
    };
    let floor = started_at - Duration::from_secs(2);
    started_at > last_change
        && crate::structure::graph_rels(cx, root_id, main).is_ok_and(|rels| {
            rels.iter().all(|rel| {
                std::fs::metadata(root.join(rel))
                    .and_then(|m| m.modified())
                    .map_or(true, |t| t < floor)
            })
        })
}

/// Start compiling `rel` of `root_id` on behalf of `actor`: joins the
/// slot's running job if it is not cancelled and [`joinable`], else joins
/// the run queued behind it, else queues one, else starts one on a worker
/// thread. Then runs the prechecks (a failed one reports nothing).
pub fn start(
    cx: &Core,
    root_id: &str,
    rel: &Utf8UnixPath,
    timeout_secs: u64,
    actor: Actor,
) -> Result<JobStarted, String> {
    let abs = super::fs::resolve_in(cx, root_id, rel.as_str())?;
    if !abs.is_file() {
        return Err(format!("not a file: {rel}"));
    }
    let main = super::fs::rel_to(&super::fs::session_root(cx, root_id)?, &abs)?;
    let out = super::main_outputs(cx.dirs().cache(), &abs)?;
    let key = SlotKey::Compile(root_id.to_string(), main.clone());
    let running = {
        let reg = cx.jobs().reg();
        let id = reg.slots.get(&key).and_then(|s| s.running.clone());
        id.and_then(|id| Some((reg.jobs.get(&id)?.started_at, id)))
    };
    let fresh = running
        .filter(|(t, _)| joinable(cx, root_id, &main, *t))
        .map(|(_, id)| id);
    let task = Task::Compile { out, timeout_secs };
    let (job, joined) = enqueue(cx, key, fresh, task, main.clone(), actor);
    let prechecks = crate::structure::precompile_checks(cx, root_id, &main)
        .map(|p| p.findings)
        .unwrap_or_default();
    Ok(JobStarted {
        job,
        joined,
        prechecks,
    })
}

/// Start exporting `main_rel` of `root_id` as `export` on behalf of
/// `actor`: joins the run queued on its destination's slot when it is the
/// same export of the same main, else queues one behind the running export
/// (superseding another queued one), else starts one on a worker thread.
pub fn start_export(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    export: Export,
    actor: Actor,
) -> Result<JobStarted, String> {
    let key = SlotKey::Export(root_id.to_string(), export.dest(cx, root_id)?);
    let task = Task::Export(export);
    let (job, joined) = enqueue(cx, key, None, task, main_rel.to_owned(), actor);
    Ok(JobStarted {
        job,
        joined,
        prechecks: Vec::new(),
    })
}

/// Put `task` of `main` for `actor` in `key`'s slot: join the running job
/// when it is `fresh` and not cancelled, else the queued one when it runs
/// the same task of the same main (a queued job of another is superseded),
/// else queue a new job behind the running one, else start it on a worker.
/// Returns the job and whether it was joined.
fn enqueue(
    cx: &Core,
    key: SlotKey,
    fresh: Option<String>,
    task: Task,
    main: Utf8UnixPathBuf,
    actor: Actor,
) -> (String, bool) {
    let mut reg = cx.jobs().reg();
    let (running, queued) = {
        let slot = reg.slots.entry(key.clone()).or_default();
        (slot.running.clone(), slot.queued.clone())
    };
    let job = |id: &String| reg.jobs.get(id);
    if let Some(r) = running
        .as_ref()
        .filter(|r| fresh.as_ref() == Some(*r) && job(r).is_some_and(|j| !j.cancel.is_cancelled()))
    {
        return (r.clone(), true);
    }
    if let Some(q) = queued {
        if job(&q).is_some_and(|j| j.task == task && j.main == main) {
            return (q, true);
        }
        reg.stop(&q, "superseded", cx.bus());
        cx.jobs().settled.notify_all();
    }
    let Registry { jobs, slots } = &mut *reg;
    let slot = slots.entry(key.clone()).or_default();
    let id = cx.jobs().next_id();
    let new = Job::new(key.clone(), task, main, actor);
    if slot.running.is_some() {
        slot.queued = Some(id.clone());
    } else {
        slot.running = Some(id.clone());
        let first = new.run(&id);
        let cx = cx.clone();
        std::thread::spawn(move || work(&cx, &key, first));
    }
    jobs.insert(id.clone(), new);
    (id, false)
}

/// Run one job to its outcome, streaming its lines to `on_line`.
fn run_task(
    cx: &Core,
    root_id: &str,
    run: &Run,
    on_line: &mut dyn FnMut(&CompileLine),
) -> JobOutcome {
    let Run {
        cancel,
        task,
        main,
        actor,
        ..
    } = run;
    match task {
        Task::Compile { out, timeout_secs } => {
            let outcome = locked(cx, root_id, main, out, cancel, *timeout_secs, on_line);
            // The log carries the approval requests, as the run's actor.
            let requests: Vec<BusEvent> = outcome
                .papers
                .approvals
                .iter()
                .map(|r| crate::widget_approval::approval_required_event(root_id, r, *actor))
                .collect();
            if let Err(e) = crate::eventlog::append(cx, &requests) {
                eprintln!("approval request not logged: {e}");
            }
            JobOutcome::Compile(outcome)
        }
        Task::Export(export) => {
            let r = export.run(cx, root_id, main, cancel);
            // A window logs its own exports.
            if *actor == Actor::Agent {
                let event = crate::bundle::event(main, export.profile(), &r, *actor);
                if let Err(e) = crate::eventlog::append(cx, std::slice::from_ref(&event)) {
                    eprintln!("export not logged: {e}");
                }
            }
            JobOutcome::Export(ExportOutcome::of(r, cancel.is_cancelled()))
        }
    }
}

/// A slot's worker: runs `first`, then each run queued behind it, until
/// the queue is empty. Each line and outcome is published as it comes.
fn work(cx: &Core, key: &SlotKey, first: Run) {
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
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run_task(cx, root_id, &run, &mut on_line)
        }))
        .unwrap_or_else(|_| run.task.ended(JobStatus::Failed, "worker lost"));
        let mut reg = cx.jobs().reg();
        reg.finish(&run.job, outcome, cx.bus());
        let queued = reg.slots.get_mut(key).and_then(|s| s.queued.take());
        next = queued.and_then(|id| {
            let j = reg.jobs.get_mut(&id)?;
            j.started_at = SystemTime::now();
            Some(j.run(&id))
        });
        if let Some(slot) = reg.slots.get_mut(key) {
            slot.running = next.as_ref().map(|r| r.job.clone());
        }
        cx.jobs().settled.notify_all();
    }
}

/// Where the outputs flock of one main lives: beside its outdir, so
/// cleaning the outputs never removes it.
pub(crate) fn lock_path(out: &super::MainOutputs) -> std::path::PathBuf {
    out.outdir.with_extension(format!("{}.lock", out.main_file))
}

/// Takes the outputs flock of `out`, which serialises writes and reads of
/// one main's outputs across processes; held until the file drops.
/// `on_wait` runs once if another holder makes it wait; a fired `cancel`
/// ends the wait with `Ok(None)`.
pub(crate) fn lock_outputs(
    out: &super::MainOutputs,
    cancel: &CancelToken,
    on_wait: &mut dyn FnMut(),
) -> Result<Option<std::fs::File>, String> {
    let path = lock_path(out);
    let failed = |e: std::io::Error| format!("outputs lock {}: {e}", path.display());
    let file = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| {
            std::fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(&path)
        })
        .map_err(failed)?;
    let mut told = false;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Some(file)),
            Err(std::fs::TryLockError::WouldBlock) => {
                if cancel.is_cancelled() {
                    return Ok(None);
                }
                if !told {
                    on_wait();
                    told = true;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(std::fs::TryLockError::Error(e)) => return Err(failed(e)),
        }
    }
}

/// The compile sequence under the outputs flock of `(root, main)`. Waiting
/// for it is cancellable.
fn locked(
    cx: &Core,
    root_id: &str,
    main: &Utf8UnixPath,
    out: &super::MainOutputs,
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
    let _lock = match lock_outputs(out, cancel, wait) {
        Ok(Some(f)) => f,
        Ok(None) => return CompileOutcome::cancelled(),
        Err(e) => return CompileOutcome::failed(CompileFailure::SpawnFailed, e),
    };
    sequence(cx, root_id, main, out, cancel, timeout_secs, on_line)
}

/// A job's record, waiting up to `wait_ms` (at most [`MAX_POLL_WAIT_MS`])
/// for it to finish: every line once finished, the last `tail` while
/// running.
pub fn poll(cx: &Core, job: &str, wait_ms: u64, tail: usize) -> Result<JobRecord, String> {
    let jobs = cx.jobs();
    let until = Instant::now() + Duration::from_millis(wait_ms.min(MAX_POLL_WAIT_MS));
    let mut reg = jobs.reg();
    loop {
        let j = reg.job(job)?;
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

/// Cancel a job, for every caller polling it: the worker kills the
/// running engine, poster renderer or converter and spawns nothing after. A settled
/// job has "nothing to cancel".
pub fn cancel(cx: &Core, job: &str) -> Result<(), String> {
    let mut reg = cx.jobs().reg();
    if reg.job(job)?.outcome.is_some() {
        return Err(String::from("nothing to cancel"));
    }
    reg.stop(job, "cancelled", cx.bus());
    cx.jobs().settled.notify_all();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    impl JobRecord {
        /// The finished compile's outcome.
        fn compiled(self) -> CompileOutcome {
            match self.outcome {
                Some(JobOutcome::Compile(o)) => o,
                other => panic!("not a finished compile: {other:?}"),
            }
        }
    }

    fn failed(missing: Option<MissingDependency>) -> engine::Compiled {
        engine::Compiled {
            status: JobStatus::Failed,
            lines: vec![maleficium_events::CompileLine {
                stream: maleficium_events::CompileStream::Stderr,
                text: String::from("error: No such file or directory (os error 2)"),
                signal: None,
            }],
            missing,
        }
    }

    fn tool(name: &str) -> Option<MissingDependency> {
        Some(MissingDependency {
            file: Some(name.into()),
            reason: MissingReason::ExternalTool,
        })
    }

    fn not_in_bundle(file: &str) -> Option<MissingDependency> {
        Some(MissingDependency {
            file: Some(file.into()),
            reason: MissingReason::NotInBundle,
        })
    }

    #[test]
    fn a_failure_names_what_is_missing_or_keeps_the_engine_stderr() {
        let biber = failure_text(&failed(tool("biber")));
        assert!(biber.starts_with("biber is not installed"), "{biber}");
        assert!(biber.contains("\\usepackage[backend=bibtex]{biblatex}"));
        assert!(!biber.contains("bundled tectonic failed"), "{biber}");
        let xindy = failure_text(&failed(tool("xindy")));
        assert!(xindy.starts_with("xindy is not installed"), "{xindy}");
        assert_eq!(
            failure_text(&failed(None)),
            "bundled tectonic failed: error: No such file or directory (os error 2)"
        );
        for file in ["maleficium-interactive.sty", "myclass.cls"] {
            assert_eq!(
                failure_text(&failed(not_in_bundle(file))),
                format!(
                    "{file} is not in the TeX bundle: add it to your project folder next to your main file."
                )
            );
        }
        // Other support files the bundle lacks keep the engine's own text.
        let text = failure_text(&failed(not_in_bundle("nofont.tfm")));
        assert!(text.starts_with("bundled tectonic failed"), "{text}");
    }

    #[test]
    fn start_rejects_outside_root() {
        let cx = &Core::default();
        let dir = crate::test_scratch::dir("job");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let canon = dunce::canonicalize(&dir).unwrap();
        super::super::fs::grant_root(cx, "job-escape", &canon.to_string_lossy()).unwrap();
        assert!(start(cx, "nope", Utf8UnixPath::new("main.tex"), 5, Actor::User).is_err());
        for bad in crate::test_scratch::escapes() {
            assert!(
                start(cx, "job-escape", Utf8UnixPath::new(bad), 5, Actor::User).is_err(),
                "{bad}"
            );
        }
    }

    fn outputs_at(dir: &std::path::Path) -> super::super::MainOutputs {
        super::super::MainOutputs {
            dir: dir.to_path_buf(),
            main_file: String::from("main.tex"),
            outdir: dir.join("out"),
            pdf_name: String::from("main.pdf"),
        }
    }

    fn compiled(status: JobStatus) -> engine::Compiled {
        engine::Compiled {
            status,
            lines: Vec::new(),
            missing: None,
        }
    }

    #[test]
    fn an_outcome_carries_the_pdf_path_or_says_why_there_is_none() {
        let o = outputs_at(std::path::Path::new("/tmp/paper"));
        let r = outcome_of(&o, Ok(&compiled(JobStatus::Success)), 120);
        let pdf = std::path::Path::new("/tmp/paper")
            .join("out")
            .join("main.pdf");
        assert_eq!(r.pdf_path, Some(pdf.to_string_lossy().into_owned()));
        assert!(r.failure.is_none() && r.message.is_empty());
        let r = outcome_of(&o, Ok(&compiled(JobStatus::TimedOut)), 120);
        assert!(r.pdf_path.is_none());
        assert_eq!(r.failure, Some(CompileFailure::EngineError));
        assert!(r.message.contains("120s"));
        let r = outcome_of(&o, Ok(&compiled(JobStatus::Cancelled)), 120);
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
    fn unknown_jobs_fail() {
        let cx = &Core::default();
        assert!(poll(cx, "job-404", 0, 10).is_err());
        assert!(cancel(cx, "job-404").is_err());
    }

    #[test]
    fn shutdown_without_jobs_is_a_no_op() {
        shutdown(&Core::default());
    }

    const POSTER_PDF: &[u8] = include_bytes!("../testdata/interactive/main.pdf");
    const POSTER_SIDECAR: &str = include_str!("../testdata/interactive/main.mfw");
    const POSTER_GLB: &[u8] = include_bytes!("../../../e2e/fixtures/interactive/models/mesh.glb");
    const POSTER_SPEC: &[u8] =
        include_bytes!("../../../e2e/fixtures/interactive/charts/ablation.vl.json");

    /// The fixture sidecar with the model's and the chart's own posters
    /// dropped, so the poster cache provides them.
    fn auto_sidecar() -> String {
        POSTER_SIDECAR
            .replace("|figures/mesh.png|", "||")
            .replace("|figures/chart.png|", "||")
    }

    /// A project whose last compile left the model and the chart without
    /// posters, so the next compile's poster phase renders them; the fake
    /// engine plays `script`. Returns the root id, the root and the outputs.
    fn poster_project(
        cx: &Core,
        name: &str,
        script: &str,
    ) -> (String, std::path::PathBuf, super::super::MainOutputs) {
        let dir = crate::test_scratch::dir(&format!("cancel-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        for (rel, bytes) in [
            ("main.tex", &b"x"[..]),
            ("models/mesh.glb", POSTER_GLB),
            ("charts/ablation.vl.json", POSTER_SPEC),
            ("widgets/demo/index.html", b"<p>hi</p>"),
            ("fake-engine.jsonl", script.as_bytes()),
        ] {
            let p = dir.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, bytes).unwrap();
        }
        let root = dunce::canonicalize(&dir).unwrap();
        let id = format!("cancel-{name}");
        crate::fs::grant_root(cx, &id, &root.to_string_lossy()).unwrap();
        let o = crate::outputs::outputs_of(cx, &id, Utf8UnixPath::new("main.tex")).unwrap();
        let _ = std::fs::remove_dir_all(&o.outdir);
        std::fs::create_dir_all(&o.outdir).unwrap();
        std::fs::write(o.outdir.join(&o.pdf_name), POSTER_PDF).unwrap();
        std::fs::write(o.outdir.join("main.mfw"), auto_sidecar()).unwrap();
        (id, root, o)
    }

    /// How many times the fake engine ran `sub`.
    fn runs(root: &std::path::Path, sub: &str) -> usize {
        std::fs::read_to_string(root.join(format!("fake-engine.count-{sub}")))
            .map_or(0, |n| n.trim().parse().unwrap())
    }

    /// Polls `job` until `done` holds for its record or it finishes (30 s
    /// at most), returning that record.
    fn poll_until(cx: &Core, job: &str, done: impl Fn(&JobRecord) -> bool) -> JobRecord {
        let t0 = std::time::Instant::now();
        let mut rec = poll(cx, job, 0, 50).unwrap();
        while !done(&rec)
            && rec.outcome.is_none()
            && t0.elapsed() < std::time::Duration::from_secs(30)
        {
            rec = poll(cx, job, 20, 50).unwrap();
        }
        rec
    }

    /// Starts a compile of `main.tex` of `id`.
    fn run(cx: &Core, id: &str, timeout_secs: u64) -> JobStarted {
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
    fn compile(cx: &Core, id: &str) -> JobRecord {
        poll(cx, &run(cx, id, 60).job, 30_000, 50).unwrap()
    }

    /// A cancel in the poster phase is accepted and runs no engine: the job
    /// settles cancelled, and the fake engine never counted a run.
    #[test]
    fn cancel_in_the_poster_window_runs_no_engine() {
        let cx = &fake_core();
        let (id, root, _) = poster_project(
            cx,
            "window",
            "{\"compile\": [{\"exit\": 0}]}\n{\"render-posters\": [{\"hang\": \"pipes-open\"}]}",
        );
        let t0 = std::time::Instant::now();
        let job = run(cx, &id, 60).job;
        // The poster child (the fake, hanging) has started.
        let started = root.join("fake-engine.count-render-posters");
        while !started.exists() && t0.elapsed() < std::time::Duration::from_secs(30) {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(started.exists(), "the worker reached its poster phase");
        cancel(cx, &job).unwrap();
        let rec = poll_until(cx, &job, |_| false).compiled();
        assert_eq!(rec.status, JobStatus::Cancelled, "{rec:?}");
        assert!(rec.pdf_path.is_none());
        assert_eq!(rec.message, "compile cancelled");
        assert_eq!(runs(&root, "compile"), 0);
        assert!(
            t0.elapsed() < std::time::Duration::from_secs(30),
            "the poster phase stopped on the cancel, not on its budget"
        );
        // Settled: a second cancel keeps the old answer.
        assert_eq!(
            cancel(cx, &job).unwrap_err(),
            String::from("nothing to cancel")
        );
    }

    /// The engine run writes `next.mfw` (beside the script) as its sidecar.
    const WRITES_NEXT: &str = concat!(
        r#"{"compile": [{"write": {"path": "{outdir}/main.mfw", "copy": "next.mfw"}}]}"#,
        "\n",
        r#"{"render-posters": [{"render": true}]}"#,
    );

    /// Poster passes over the project's current sidecar, as a compile's
    /// first pass runs them, so the cache holds what they render.
    fn warm(cx: &Core, id: &str) {
        crate::papers::prepare(
            cx,
            id,
            Utf8UnixPath::new("main.tex"),
            Pass::BeforeFirst,
            &CancelToken::new(),
            &mut |_| {},
        );
    }

    /// A run whose widget list changes the poster map, with nothing to
    /// render, runs the engine again; a compile that changes nothing runs
    /// it once.
    #[test]
    fn a_changed_poster_map_reruns_the_engine_once() {
        let cx = &fake_core();
        let (id, root, _) = poster_project(cx, "map-change", WRITES_NEXT);
        warm(cx, &id);
        assert_eq!(runs(&root, "render-posters"), 1);
        // The edit gives the chart its own poster: its map entry goes.
        let next = POSTER_SIDECAR.replace("|figures/mesh.png|", "||");
        std::fs::write(root.join("next.mfw"), next).unwrap();
        let rec = compile(cx, &id).compiled();
        assert_eq!(rec.status, JobStatus::Success, "{rec:?}");
        assert_eq!(runs(&root, "compile"), 2, "the map changed: one rerun");
        assert_eq!(runs(&root, "render-posters"), 1, "nothing rendered");
        assert_eq!(compile(cx, &id).status(), JobStatus::Success);
        assert_eq!(runs(&root, "compile"), 3, "nothing changed: no rerun");
    }

    /// A widget edited back to a state whose poster is still cached renders
    /// nothing, but its map entry moves to that key: the engine runs again
    /// so the pdf shows it.
    #[test]
    fn a_cached_poster_under_a_new_key_reruns_the_engine() {
        let cx = &fake_core();
        let (id, root, o) = poster_project(cx, "cached-key", WRITES_NEXT);
        let short =
            auto_sidecar().replace("|height=142.26378pt|Ablation", "|height=100pt|Ablation");
        std::fs::write(o.outdir.join("main.mfw"), &short).unwrap();
        warm(cx, &id);
        std::fs::write(o.outdir.join("main.mfw"), auto_sidecar()).unwrap();
        warm(cx, &id);
        assert_eq!(runs(&root, "render-posters"), 2, "both chart states cached");
        std::fs::write(root.join("next.mfw"), &short).unwrap();
        let rec = compile(cx, &id);
        let outcome = rec.clone().compiled();
        assert_eq!(outcome.status, JobStatus::Success, "{:?}", rec.lines);
        assert_eq!(runs(&root, "render-posters"), 2, "nothing rendered");
        assert_eq!(
            runs(&root, "compile"),
            2,
            "the chart's key moved: one rerun"
        );
        assert!(
            !outcome
                .diagnostics
                .iter()
                .any(|d| d.message.contains("has no poster")),
            "every poster exists: no placeholder warns {:?}",
            outcome.diagnostics
        );
    }

    /// A poster that fails to render leaves the compile green and warns on
    /// its widget that the PDF shows a placeholder.
    #[test]
    fn a_poster_that_fails_to_render_warns_on_its_widget() {
        let cx = &fake_core();
        let script = concat!(
            r#"{"compile": [{"write": {"path": "{outdir}/main.mfw", "copy": "next.mfw"}}]}"#,
            "\n",
            r#"{"render-posters": [{"error": "boom"}, {"error": "boom"}]}"#,
        );
        let (id, root, _) = poster_project(cx, "no-poster", script);
        std::fs::write(root.join("next.mfw"), auto_sidecar()).unwrap();
        let outcome = compile(cx, &id).compiled();
        assert_eq!(outcome.status, JobStatus::Success, "{outcome:?}");
        let warned: Vec<&str> = outcome
            .diagnostics
            .iter()
            .filter(|d| d.severity == maleficium_structure::Severity::Warning)
            .map(|d| d.message.as_str())
            .collect();
        for w in ["fig-mesh", "fig-chart"] {
            let want = format!("widget {w} has no poster: boom; the PDF shows a placeholder");
            assert!(warned.contains(&want.as_str()), "{warned:?}");
        }
    }

    /// A core whose engine is the fake: each project's `fake-engine.jsonl`
    /// scripts it.
    fn fake_core() -> Core {
        fake_core_on(crate::Dirs::scratch())
    }

    /// [`fake_core`] on `dirs`.
    fn fake_core_on(dirs: crate::Dirs) -> Core {
        Core::new(crate::CoreConfig {
            dirs,
            engine: crate::EngineCfg {
                exe: Some(crate::testing::fake_engine()),
                ..Default::default()
            },
            poster_exe: Some(crate::testing::fake_engine()),
        })
    }

    /// A project of one main file whose engine runs play `script`.
    fn scripted(cx: &Core, name: &str, script: &str) -> String {
        let dir = crate::test_scratch::dir(&format!("scripted-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("main.tex"), "x").unwrap();
        std::fs::write(dir.join("fake-engine.jsonl"), script).unwrap();
        let root = dunce::canonicalize(&dir).unwrap();
        let id = format!("scripted-{name}");
        crate::fs::grant_root(cx, &id, &root.to_string_lossy()).unwrap();
        id
    }

    /// A paper whose package is older than the app gets one error, on its
    /// main file. The next engine run clears it, whether that run fails or
    /// the paper no longer loads the package; a current sidecar outlives a
    /// failed run.
    #[test]
    fn an_old_package_is_one_error_until_the_next_run() {
        let cx = &fake_core();
        let old = r#"{"compile": [{"write": {"path": "{outdir}/main.mfw", "text": "mfw 1\nwidget|a|custom|html:w/a\nwidget|b|custom|html:w/b\n"}}]}"#;
        let current =
            r#"{"compile": [{"write": {"path": "{outdir}/main.mfw", "text": "mfw 2\n"}}]}"#;
        let fails = r#"{"compile": [{"err": "error: main.tex:3: Undefined control sequence"}, {"exit": 1}]}"#;
        let bare = r#"{"compile": []}"#;
        let runs = [old, fails, old, bare, current, fails];
        let id = scripted(cx, "old-package", &runs.join("\n"));
        let error = |line: u32, message: &str| maleficium_structure::Diagnostic {
            path: Some("main.tex".into()),
            line,
            message: message.into(),
            severity: maleficium_structure::Severity::Error,
            external: false,
        };
        let told = [error(1, crate::widgets::OLD_PACKAGE)];
        let failed = [error(3, "Undefined control sequence")];
        for (n, want) in [&told[..], &failed, &told, &[], &[], &failed]
            .into_iter()
            .enumerate()
        {
            assert_eq!(compile(cx, &id).compiled().diagnostics, want, "run {n}");
        }
        let o = crate::outputs::outputs_of(cx, &id, Utf8UnixPath::new("main.tex")).unwrap();
        assert!(crate::widgets::sidecar_file(&o).is_file());
    }

    const HANG: &str = r#"{"compile": [{"out": "started"}, {"hang": "pipes-open"}]}"#;

    #[test]
    fn engine_lines_reach_the_job_and_subscribers_while_it_runs() {
        let cx = &fake_core();
        let events = cx.subscribe("test");
        let id = scripted(
            cx,
            "stream",
            r#"{"compile": [{"out": "first"}, {"err": "second"}, {"sleep_ms": 1500}, {"write": {"path": "{outdir}/main.pdf", "text": "%PDF"}}]}"#,
        );
        let job = run(cx, &id, 60).job;
        let live = poll_until(cx, &job, |r| r.lines.iter().any(|l| l == "second"));
        assert_eq!(live.status(), JobStatus::Running, "{live:?}");
        assert!(live.lines.iter().any(|l| l == "first"), "{live:?}");
        let rec = poll_until(cx, &job, |_| false).compiled();
        assert!(rec.failure.is_none() && rec.pdf_path.is_some(), "{rec:?}");
        let heard: Vec<JobUpdate> = events
            .try_iter()
            .map(
                |SessionEvent::Job {
                     job: j,
                     kind,
                     main,
                     update,
                     ..
                 }| {
                    assert_eq!(
                        (j.as_str(), kind, main.as_str()),
                        (job.as_str(), JobKind::Compile, "main.tex")
                    );
                    update
                },
            )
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
        let cx = &fake_core();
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
            let rec = compile(cx, &id).compiled();
            assert_eq!(rec.failure, Some(CompileFailure::EngineError));
            assert_eq!(rec.message, message);
        }
    }

    /// The deadline runs from the spawn: an engine that hangs with its
    /// output open still times out.
    #[test]
    fn an_engine_hanging_with_its_output_open_times_out() {
        let cx = &fake_core();
        let id = scripted(cx, "hang", HANG);
        let t0 = std::time::Instant::now();
        let job = run(cx, &id, 1).job;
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
        let cx = &fake_core();
        let id = scripted(cx, "cancel", HANG);
        let t0 = std::time::Instant::now();
        let job = run(cx, &id, 60).job;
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
    }

    /// Holds the outputs flock of `main.tex` of `id`, as a compile in
    /// another process would, until the file drops.
    fn hold_lock(cx: &Core, id: &str) -> std::fs::File {
        let o = crate::outputs::outputs_of(cx, id, Utf8UnixPath::new("main.tex")).unwrap();
        let path = lock_path(&o);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let f = std::fs::File::create(path).unwrap();
        f.lock().unwrap();
        f
    }

    /// A watched project of one main file written long before any job, so
    /// no graph file is within 2 s of one, and a watcher already answering
    /// flushes, so its start time precedes any job; its engine runs exit 0.
    fn watched(cx: &Core, name: &str) -> (String, std::path::PathBuf) {
        let id = scripted(cx, name, r#"{"compile": [{"exit": 0}]}"#);
        let root = crate::fs::session_root(cx, &id).unwrap();
        std::fs::File::options()
            .write(true)
            .open(root.join("main.tex"))
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(60))
            .unwrap();
        crate::watch::start(cx, &id).unwrap();
        assert!(crate::watch::flush(cx, &id).is_some(), "watcher answers");
        (id, root)
    }

    /// One slot per main: with a watcher and nothing changed, a second
    /// start joins the running job; after an edit, or once it is cancelled,
    /// it queues one run, which later starts join; without a watcher it
    /// always queues. Two cores on one root take turns on the outputs flock.
    #[test]
    fn starts_join_or_queue_and_cores_take_turns() {
        let cx = &fake_core();
        let (id, root) = watched(cx, "join");
        let lock = hold_lock(cx, &id);
        let a = run(cx, &id, 60);
        let b = run(cx, &id, 60);
        assert!(!a.joined, "{a:?}");
        assert!(b.joined && b.job == a.job, "nothing changed: {b:?}");
        std::fs::write(root.join("main.tex"), "y").unwrap();
        let c = run(cx, &id, 60);
        assert!(!c.joined && c.job != a.job, "edited since a started: {c:?}");
        let d = run(cx, &id, 60);
        assert!(
            d.joined && d.job == c.job,
            "the queued run takes later starts: {d:?}"
        );
        drop(lock);
        assert_eq!(compile_status(cx, &c.job), JobStatus::Success);
        assert_eq!(runs(&root, "compile"), 2, "a, then the queued c");

        let (cancelled, _) = watched(cx, "join-cancelled");
        let lock = hold_lock(cx, &cancelled);
        let g = run(cx, &cancelled, 60);
        cancel(cx, &g.job).unwrap();
        let h = run(cx, &cancelled, 60);
        assert!(!h.joined && h.job != g.job, "g was cancelled: {h:?}");
        drop(lock);
        assert_eq!(compile_status(cx, &h.job), JobStatus::Success);

        crate::watch::stop(cx, &id).unwrap();
        let lock = hold_lock(cx, &id);
        let e = run(cx, &id, 60);
        let f = run(cx, &id, 60);
        assert!(!f.joined && f.job != e.job, "no watcher: {f:?}");
        drop(lock);
        assert_eq!(compile_status(cx, &f.job), JobStatus::Success);

        let other = &fake_core_on(cx.dirs().clone());
        let id = scripted(
            cx,
            "turns",
            concat!(
                r#"{"compile": [{"out": "started"}, {"hang": "pipes-open"}]}"#,
                "\n",
                r#"{"compile": [{"exit": 0}]}"#
            ),
        );
        let root = crate::fs::session_root(cx, &id).unwrap();
        crate::fs::grant_root(other, &id, &root.to_string_lossy()).unwrap();
        let first = run(cx, &id, 60).job;
        poll_until(cx, &first, |r| r.lines.iter().any(|l| l == "started"));
        let second = run(other, &id, 60).job;
        let waiting = poll_until(other, &second, |r| {
            r.lines
                .iter()
                .any(|l| l.starts_with("waiting for another compile"))
        });
        assert_eq!(waiting.status(), JobStatus::Running, "{waiting:?}");
        assert_eq!(runs(&root, "compile"), 1, "the second core waits its turn");
        cancel(cx, &first).unwrap();
        assert_eq!(compile_status(other, &second), JobStatus::Success);
        assert_eq!(runs(&root, "compile"), 2);
    }

    /// How `job` ended, waiting for it.
    fn compile_status(cx: &Core, job: &str) -> JobStatus {
        poll(cx, job, 30_000, 50).unwrap().status()
    }
}
