//! Compiles and exports as jobs. Each runs on a thread of its own, once the
//! jobs before it that it waits for have ended: the compiles of its main file and
//! the jobs of its own kind there. So the order the jobs were asked for in is the
//! queue.

use crate::log;
use crate::session::SessionEvent;
use crate::{Actor, Service, compile};
use mfw_papers::bundle::{BundleExported, Export};
use mfw_project::outputs::{CompileOutcome, JobStatus, MainOutputs};
use mfw_project::proc::CancelToken;
use mfw_project::tex::{self, Install, TexFiles, TexInstall};
use mfw_project::{Project, RootId, now_ms};
use serde::Serialize;
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use ts_rs::TS;
use typed_path::Utf8UnixPathBuf;

/// The longest a [`poll`] waits.
pub(crate) const MAX_POLL_WAIT_MS: u64 = 60_000;
/// How many jobs that ended can still be polled.
const ENDED_KEPT: usize = 100;
/// How many of the last lines that a job printed are kept.
pub(crate) const LINES_KEPT: usize = 500;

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

/// What a job does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum JobKind {
    Compile,
    Bundle,
    Preview,
}

/// A job as every client sees it. A [`SessionEvent::Job`] has the whole of it
/// each time it moves on.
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
    /// Behind another job of its main file.
    Waiting,
    /// It gets the TeX files first.
    Installing(TexFiles),
    Running {
        /// When it began, after any install, in milliseconds since 1970.
        since_ms: u64,
        /// What the engine said last that it runs, such as `Running TeX ...`; empty
        /// before that, and for an export.
        doing: String,
    },
    Ended {
        outcome: JobOutcome,
    },
}

/// What a poll returns.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PolledJob {
    #[serde(flatten)]
    pub job: JobInfo,
    /// The last lines it printed.
    pub lines: Vec<String>,
}

/// What a start answers.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct JobStarted {
    /// The job to poll: a new one, or the same one that was waiting already.
    pub job: String,
    /// The main file the job compiles or exports (root-relative).
    #[ts(as = "String")]
    pub main_rel: Utf8UnixPathBuf,
    pub joined: bool,
    /// The TeX files are not on this computer: the job installs them first.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub tex_install: Option<TexInstall>,
    /// Files of the project whose unsaved text, in any client, differs from
    /// the disk the job reads.
    #[ts(as = "Vec<String>")]
    pub unsaved: Vec<Utf8UnixPathBuf>,
}

/// What a job runs.
#[derive(Clone, PartialEq)]
pub(crate) enum Task {
    Compile,
    Export(Export),
}

/// What was asked for.
pub(crate) struct Job {
    pub(crate) id: String,
    pub(crate) task: Task,
    pub(crate) root: RootId,
    /// The main file, root-relative, and its outputs.
    pub(crate) main: Utf8UnixPathBuf,
    pub(crate) out: MainOutputs,
    pub(crate) actor: Actor,
    pub(crate) cancel: CancelToken,
}

impl Job {
    /// Whether it runs only once `before`, asked for earlier, has ended.
    fn waits_for(&self, before: &Job) -> bool {
        self.out == before.out
            && (before.kind() == JobKind::Compile || before.kind() == self.kind())
    }

    fn kind(&self) -> JobKind {
        match self.task {
            Task::Compile => JobKind::Compile,
            Task::Export(Export::Bundle(_)) => JobKind::Bundle,
            Task::Export(Export::Page { .. }) => JobKind::Preview,
        }
    }

    /// How it ended, when `why` kept it from its work.
    pub(crate) fn stopped(&self, why: String) -> (JobStatus, String) {
        if self.cancel.is_cancelled() {
            (JobStatus::Cancelled, "cancelled".to_owned())
        } else {
            (JobStatus::Failed, why)
        }
    }

    fn ended(&self, (status, message): (JobStatus, String)) -> JobOutcome {
        match self.task {
            Task::Compile => JobOutcome::Compile(CompileOutcome::new(status, message)),
            Task::Export(_) => JobOutcome::Export(ExportOutcome {
                status,
                message,
                exported: None,
            }),
        }
    }
}

/// A job and how far it is.
struct Tracked {
    job: Arc<Job>,
    state: JobState,
    /// The last [`LINES_KEPT`] it printed.
    lines: VecDeque<String>,
}

impl Tracked {
    fn is_open(&self) -> bool {
        !matches!(self.state, JobState::Ended { .. })
    }

    fn info(&self) -> JobInfo {
        let job = &self.job;
        JobInfo {
            id: job.id.clone(),
            kind: job.kind(),
            main: job.main.clone(),
            actor: job.actor,
            state: self.state.clone(),
        }
    }

    /// Tell the clients where it is. The lock on the jobs keeps the events in order.
    fn tell(&self, cx: &Service) {
        cx.bus().publish(&self.event());
    }

    fn event(&self) -> SessionEvent {
        SessionEvent::Job {
            root_id: self.job.root,
            job: self.info(),
        }
    }
}

/// The session's jobs, in the order they were asked for.
#[derive(Default)]
pub(crate) struct Jobs {
    all: Mutex<Vec<Tracked>>,
    /// A job ended or was cancelled.
    moved: Condvar,
}

impl Jobs {
    fn all(&self) -> MutexGuard<'_, Vec<Tracked>> {
        mfw_project::lock(&self.all)
    }

    pub(crate) fn is_idle(&self) -> bool {
        !self.all().iter().any(Tracked::is_open)
    }

    /// What `f` answers, when nobody asked for a job of the main file of `out` that
    /// waits or runs. The page that the app itself makes of it is cancelled first.
    /// None starts meanwhile.
    pub(crate) fn unless_open<T>(&self, out: &MainOutputs, f: impl FnOnce() -> T) -> Option<T> {
        let mut is_asked = false;
        let own_runs = |all: &mut Vec<Tracked>| {
            let of_main = |t: &&Tracked| t.is_open() && t.job.out == *out;
            is_asked = all
                .iter()
                .filter(of_main)
                .any(|t| t.job.actor != Actor::App);
            if !is_asked {
                self.stop(all, |t| t.job.out == *out);
            }
            !is_asked && all.iter().any(|t| of_main(&t))
        };
        let ended = self.moved.wait_while(self.all(), own_runs);
        let _all = ended.unwrap_or_else(PoisonError::into_inner);
        (!is_asked).then(f)
    }

    /// Cancel the jobs that `which` picks, and wake those that wait.
    fn stop(&self, all: &[Tracked], which: impl Fn(&Tracked) -> bool) {
        for t in all.iter().filter(|t| t.is_open() && which(t)) {
            t.job.cancel.cancel();
        }
        self.moved.notify_all();
    }
}

/// The job `id` is at `state`.
fn set(cx: &Service, id: &str, state: JobState) {
    let mut all = cx.jobs().all();
    if let Some(t) = all.iter_mut().find(|t| t.job.id == id) {
        t.state = state;
        t.tell(cx);
    }
}

/// The engine printed `line` for the job `id`.
pub(crate) fn print(cx: &Service, id: &str, line: &str) {
    let mut all = cx.jobs().all();
    let Some(t) = all.iter_mut().find(|t| t.job.id == id) else {
        return;
    };
    if t.lines.len() == LINES_KEPT {
        t.lines.pop_front();
    }
    t.lines.push_back(line.to_owned());
    if let Some(note) = line.strip_prefix("note: ")
        && (note.starts_with("Running") || note.starts_with("Rerunning"))
        && let JobState::Running { doing, .. } = &mut t.state
    {
        *doing = note.to_owned();
        t.tell(cx);
    }
}

/// Start `task` on the main file of `out`, `main` in the project `p`, or join
/// the same job when it still waits: it reads the files as they are when it runs.
/// Nothing joins a running job, which may have read them already, and no export one
/// from before a later compile, whose PDF it is to have.
pub(crate) fn start(
    cx: &Service,
    p: &Project,
    main: Utf8UnixPathBuf,
    out: MainOutputs,
    task: Task,
    actor: Actor,
) -> Result<JobStarted, String> {
    let root = p.id();
    let mut all = cx.jobs().all();
    let same = |t: &&Tracked| {
        t.state == JobState::Waiting
            && !t.job.cancel.is_cancelled()
            && (&t.job.task, t.job.root, &t.job.main) == (&task, root, &main)
    };
    let is_later = |t: &&Tracked| {
        task == Task::Compile || t.job.kind() != JobKind::Compile || t.job.out != out
    };
    let mut later = all.iter().rev().take_while(is_later);
    let waiting = later.find(same).map(|t| t.job.id.clone());
    let joined = waiting.is_some();
    let id = match waiting {
        Some(id) => id,
        None => {
            let job = Arc::new(Job {
                id: new_id(),
                task,
                root,
                main: main.clone(),
                out,
                actor,
                cancel: CancelToken::new(),
            });
            let (session, own) = (cx.clone(), job.clone());
            std::thread::Builder::new()
                .spawn(move || work(&session, &own))
                .map_err(|e| format!("could not start a thread for {main}: {e}"))?;
            let id = job.id.clone();
            let new = Tracked {
                job,
                state: JobState::Waiting,
                lines: VecDeque::new(),
            };
            new.tell(cx);
            all.push(new);
            id
        }
    };
    drop(all);
    Ok(JobStarted {
        job: id,
        main_rel: main,
        joined,
        tex_install: tex::to_install(&cx.engine().tex),
        unsaved: mfw_project::unsaved::files(p),
    })
}

/// The thread of `job`: waits for its turn, runs it and tells how it ended. The
/// log has its end before a client hears of it.
fn work(cx: &Service, job: &Job) {
    let jobs = cx.jobs();
    let waits = |all: &mut Vec<Tracked>| {
        let mut before = all.iter().take_while(|t| t.job.id != job.id);
        !job.cancel.is_cancelled() && before.any(|t| t.is_open() && job.waits_for(&t.job))
    };
    let turn = jobs.moved.wait_while(jobs.all(), waits);
    drop(turn.unwrap_or_else(PoisonError::into_inner));
    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(cx, job)));
    let ran = ran.unwrap_or_else(|_| Err("Maleficium failed here".to_owned()));
    let outcome = ran.unwrap_or_else(|why| job.ended(job.stopped(why)));
    let ran_ms = match jobs.all().iter().find(|t| t.job.id == job.id) {
        Some(Tracked {
            state: JobState::Running { since_ms, .. },
            ..
        }) => now_ms().saturating_sub(*since_ms),
        _ => 0,
    };
    log::job_ended(cx, job, &outcome, ran_ms as f64 / 1000.0);
    set(cx, &job.id, JobState::Ended { outcome });
    let mut all = jobs.all();
    if all.iter().filter(|t| !t.is_open()).count() > ENDED_KEPT
        && let Some(oldest) = all.iter().position(|t| !t.is_open())
    {
        all.remove(oldest);
    }
    jobs.moved.notify_all();
}

/// Runs `job`, which installs the TeX files when they are not there.
fn run(cx: &Service, job: &Job) -> Result<JobOutcome, String> {
    if job.cancel.is_cancelled() {
        return Err("cancelled".to_owned());
    }
    let runs = || {
        let (since_ms, doing) = (now_ms(), String::new());
        set(cx, &job.id, JobState::Running { since_ms, doing });
    };
    runs();
    let p = cx.project(job.root)?;
    let mut logged = log::install(cx, job.actor, job.root, &job.cancel);
    let on_install = &mut |install: Install<'_>| {
        logged(&install);
        match install {
            Install::At(at) => set(cx, &job.id, JobState::Installing(at)),
            Install::Ended(_) => runs(),
        }
    };
    match &job.task {
        Task::Compile => {
            log::compiling(cx, job);
            Ok(JobOutcome::Compile(compile::run(cx, &p, job, on_install)))
        }
        Task::Export(export) => {
            let exported = export.run(&p, cx.engine(), &job.main, &job.cancel, on_install)?;
            Ok(JobOutcome::Export(ExportOutcome {
                status: JobStatus::Success,
                message: String::new(),
                exported: Some(exported),
            }))
        }
    }
}

/// No other session's job has the same.
fn new_id() -> String {
    use std::hash::{BuildHasher, RandomState};
    format!("job-{:016x}", RandomState::new().hash_one(now_ms()))
}

fn unknown(id: &str) -> String {
    format!("no job {id} here: after a restart of Maleficium, start it again")
}

/// A job and the last `tail` of its lines, waiting up to `wait_ms` for its end.
pub(crate) fn poll(cx: &Service, id: &str, wait_ms: u64, tail: usize) -> Result<PolledJob, String> {
    let jobs = cx.jobs();
    let runs = |all: &mut Vec<Tracked>| all.iter().any(|t| t.job.id == id && t.is_open());
    let wait = Duration::from_millis(wait_ms.min(MAX_POLL_WAIT_MS));
    let waited = jobs.moved.wait_timeout_while(jobs.all(), wait, runs);
    let all = waited.unwrap_or_else(PoisonError::into_inner).0;
    let t = (all.iter().find(|t| t.job.id == id)).ok_or_else(|| unknown(id))?;
    Ok(PolledJob {
        job: t.info(),
        lines: (t.lines.iter().skip(t.lines.len().saturating_sub(tail)))
            .cloned()
            .collect(),
    })
}

/// Cancel a job, for everyone who follows it.
pub(crate) fn cancel(cx: &Service, id: &str) -> Result<(), String> {
    let all = cx.jobs().all();
    let t = (all.iter().find(|t| t.job.id == id)).ok_or_else(|| unknown(id))?;
    if !t.is_open() {
        return Err("nothing to cancel".to_owned());
    }
    cx.jobs().stop(&all, |t| t.job.id == id);
    Ok(())
}

/// Tell `client` of every job that waits or runs.
pub(crate) fn tell_open(cx: &Service, client: u64) {
    for t in cx.jobs().all().iter().filter(|t| t.is_open()) {
        cx.bus().send(client, t.event());
    }
}

impl Service {
    /// Cancel every job and give the engines a second to end.
    pub fn shutdown(&self) {
        let all = self.jobs().all();
        self.jobs().stop(&all, |_| true);
        let open = |all: &mut Vec<Tracked>| all.iter().any(Tracked::is_open);
        let second = Duration::from_secs(1);
        drop(self.jobs().moved.wait_timeout_while(all, second, open));
    }
}
