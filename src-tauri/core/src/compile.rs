//! Compile jobs against explicit session roots: each job runs the one
//! compile sequence on a worker thread and is polled or cancelled by id.

use crate::Core;
use typed_path::Utf8UnixPath;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use maleficium_structure::{
    CompilePhase, Diagnostic, FetchOutcome, LineSignal, MissingDependency, MissingReason,
};

use maleficium_events::{Actor, BusEvent, CompileFailure, CompileLine};

use super::engine;
use crate::papers::{self, PapersNotes, Pass, Rerun};
use crate::proc::CancelToken;

/// One compile timeout for every adapter: the MCP job service and the CLI
/// export both give the engine this long before killing it.
pub const COMPILE_TIMEOUT_SECS: u64 = 120;

/// How a compile job resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
#[derive(Debug, Clone, PartialEq)]
pub struct CompileOutcome {
    /// Never [`JobStatus::Running`].
    pub status: JobStatus,
    /// Why there is no pdf; `None` on success and on a cancel.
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

/// What a poll returns: the job's lines and progress so far, and its
/// outcome once it finished.
#[derive(Debug, Clone)]
pub struct JobRecord {
    /// Every line once finished; the last few while running.
    pub lines: Vec<String>,
    pub progress: Progress,
    pub outcome: Option<CompileOutcome>,
}

impl JobRecord {
    /// The outcome's status, or [`JobStatus::Running`].
    pub fn status(&self) -> JobStatus {
        self.outcome
            .as_ref()
            .map_or(JobStatus::Running, |o| o.status)
    }
}

/// How far a job got: the latest phase its lines signalled, and the TeX
/// support files it downloaded on the way.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, schemars::JsonSchema)]
pub struct Progress {
    /// `None` until the engine reports a phase.
    pub phase: Option<CompilePhase>,
    /// What the phase is about (a rerun's reason, a tool or file name).
    #[serde(skip_serializing_if = "Option::is_none")]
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

struct LiveJob {
    /// Fired by cancel: the running engine or poster child is killed, and
    /// no later run spawns.
    cancel: CancelToken,
    /// Set by the worker once its record is ready; a cancel past this point
    /// is "nothing to cancel", as before.
    done: Arc<AtomicBool>,
    lines: Vec<String>,
    progress: Progress,
    done_tx: Option<std::sync::mpsc::Sender<JobRecord>>,
    done_rx: Option<std::sync::mpsc::Receiver<JobRecord>>,
    /// The final record once a poll has taken it off the channel, so every
    /// later poll (a second viewer, a model and a View) sees the same result.
    finished: Option<JobRecord>,
}

/// Compile jobs by id.
#[derive(Default)]
pub(crate) struct Jobs {
    live: Mutex<HashMap<String, LiveJob>>,
    next: AtomicU64,
}

impl Jobs {
    /// The live jobs, locked; a poisoned lock still holds them.
    fn live(&self) -> std::sync::MutexGuard<'_, HashMap<String, LiveJob>> {
        self.live.lock().unwrap_or_else(PoisonError::into_inner)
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
        Err(message) => {
            return CompileOutcome {
                status: JobStatus::Failed,
                failure: Some(CompileFailure::SpawnFailed),
                message,
                missing: None,
                diagnostics: Vec::new(),
                pdf_path: None,
                papers: PapersNotes::default(),
            };
        }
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
        JobStatus::Cancelled | JobStatus::Running => (None, String::from("compile cancelled")),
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
    let mut posters_failed = Vec::new();
    if matches!(&compiled, Ok(c) if c.status == JobStatus::Success) && !off() {
        let p = papers::prepare(
            cx,
            root_id,
            main_rel,
            Pass::AfterSuccess,
            cancel,
            &mut |t| on_line(&status(t)),
        );
        posters_failed = p.failed;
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
    if outcome.status == JobStatus::Success && !off() {
        outcome.papers = papers::finished(cx, root_id, main_rel, posters_failed, &mut |t| {
            on_line(&status(t))
        });
    }
    match crate::structure::diagnostics(cx, root_id, main_rel, usize::MAX) {
        Ok(d) => outcome.diagnostics = d.diagnostics,
        Err(e) => on_line(&status(format!("diagnostics: {e}"))),
    }
    outcome
}

/// Cancel every live compile and give the workers a second to kill their
/// children: the process exit hook calls this.
pub fn shutdown(cx: &Core) {
    let jobs: Vec<(String, Arc<AtomicBool>)> = cx
        .jobs()
        .live()
        .iter()
        .map(|(id, job)| (id.clone(), job.done.clone()))
        .collect();
    for (id, _) in &jobs {
        // necro-allow rust/swallowed-error: cancel refuses only a job that finished or left the registry, which has no child left to kill
        let _ = cancel(cx, id);
    }
    let until = std::time::Instant::now() + std::time::Duration::from_secs(1);
    while jobs.iter().any(|(_, done)| !done.load(Ordering::SeqCst))
        && std::time::Instant::now() < until
    {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// Start a compile job: resolves paths, then runs the compile sequence on a
/// worker thread. Returns the job id immediately; poll for the record.
pub fn run(
    cx: &Core,
    root_id: &str,
    rel: &Utf8UnixPath,
    timeout_secs: u64,
) -> Result<String, String> {
    let abs = super::fs::resolve_in(cx, root_id, rel.as_str())?;
    if !abs.is_file() {
        return Err(format!("not a file: {}", rel));
    }
    let out = super::main_outputs(cx.dirs().cache(), &abs)?;

    let id = cx.jobs().next_id();
    let cancel = CancelToken::new();
    let done = Arc::new(AtomicBool::new(false));
    let (tx, rx) = std::sync::mpsc::channel();
    cx.jobs().live().insert(
        id.clone(),
        LiveJob {
            cancel: cancel.clone(),
            done: done.clone(),
            lines: Vec::new(),
            progress: Progress::default(),
            done_tx: Some(tx),
            done_rx: Some(rx),
            finished: None,
        },
    );

    let job_id = id.clone();
    let (root_id, rel) = (root_id.to_string(), rel.to_owned());
    let cx = cx.clone();
    std::thread::spawn(move || {
        let cx = &cx;
        let mut on_line = |l: &CompileLine| {
            if let Some(job) = cx.jobs().live().get_mut(&job_id) {
                job.lines.push(l.text.clone());
                job.progress.note(l.signal.as_ref());
            }
        };
        let outcome = sequence(
            cx,
            &root_id,
            &rel,
            &out,
            &cancel,
            timeout_secs,
            &mut on_line,
        );
        // No window hears this run: the log carries the approval requests.
        let requests: Vec<BusEvent> = outcome
            .papers
            .approvals
            .iter()
            .map(|r| crate::widget_approval::approval_required_event(&root_id, r, Actor::Agent))
            .collect();
        if let Err(e) = crate::eventlog::append(cx, &requests) {
            eprintln!("approval request not logged: {e}");
        }
        if let Some(job) = cx.jobs().live().get_mut(&job_id) {
            job.done.store(true, Ordering::SeqCst);
            // The record keeps the whole stream: every run and status line.
            let record = JobRecord {
                lines: job.lines.clone(),
                progress: job.progress.clone(),
                outcome: Some(outcome),
            };
            if let Some(tx) = job.done_tx.take() {
                // necro-allow rust/swallowed-error: the receiver lives in this same job entry, held here under the lock, so the send cannot fail
                let _ = tx.send(record);
            }
        }
    });

    Ok(id)
}

/// Non-blocking poll: running jobs report collected lines so far; finished
/// jobs report the final record.
pub fn poll(cx: &Core, job_id: &str, tail_lines: usize) -> Result<JobRecord, String> {
    let mut guard = cx.jobs().live();
    let job = guard
        .get_mut(job_id)
        .ok_or_else(|| format!("unknown job: {}", job_id))?;
    if let Some(record) = &job.finished {
        return Ok(record.clone());
    }
    if let Some(rx) = job.done_rx.take() {
        match rx.try_recv() {
            Ok(record) => {
                job.finished = Some(record.clone());
                return Ok(record);
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                job.done_rx = Some(rx);
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                let record = JobRecord {
                    lines: job.lines.clone(),
                    progress: job.progress.clone(),
                    outcome: Some(CompileOutcome {
                        status: JobStatus::Failed,
                        failure: Some(CompileFailure::EngineError),
                        message: String::from("compile worker lost"),
                        missing: None,
                        diagnostics: Vec::new(),
                        pdf_path: None,
                        papers: PapersNotes::default(),
                    }),
                };
                job.finished = Some(record.clone());
                return Ok(record);
            }
        }
    }
    let n = job.lines.len();
    let start = n.saturating_sub(tail_lines.max(1));
    Ok(JobRecord {
        lines: job.lines[start..].to_vec(),
        progress: job.progress.clone(),
        outcome: None,
    })
}

/// Cancel a running job: its worker kills the running engine or poster
/// renderer within one poll and spawns nothing after. A settled job keeps
/// the old "nothing to cancel".
pub fn cancel(cx: &Core, job_id: &str) -> Result<String, String> {
    let mut guard = cx.jobs().live();
    let job = guard
        .get_mut(job_id)
        .ok_or_else(|| format!("unknown job: {}", job_id))?;
    if job.finished.is_some() || job.done.load(Ordering::SeqCst) {
        return Err(String::from("nothing to cancel"));
    }
    job.cancel.cancel();
    Ok(String::from("cancelled"))
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn record(status: JobStatus) -> JobRecord {
        let o = outputs_at(std::path::Path::new("/tmp/paper"));
        JobRecord {
            lines: vec![String::from("done")],
            progress: Progress::default(),
            outcome: Some(outcome_of(&o, Ok(&compiled(status)), 120)),
        }
    }

    fn live_with_channel(cx: &Core, id: &str) -> std::sync::mpsc::Sender<JobRecord> {
        let (tx, rx) = std::sync::mpsc::channel();
        cx.jobs().live.lock().unwrap().insert(
            id.to_string(),
            LiveJob {
                cancel: CancelToken::new(),
                done: Arc::new(AtomicBool::new(false)),
                lines: Vec::new(),
                progress: Progress::default(),
                done_tx: None,
                done_rx: Some(rx),
                finished: None,
            },
        );
        tx
    }

    /// A model and a View both poll one job: the finished record is the
    /// answer every time, not "worker lost" after the first reader.
    #[test]
    fn a_finished_job_answers_every_poll_the_same() {
        let cx = &Core::default();
        let tx = live_with_channel(cx, "job-1");
        assert_eq!(poll(cx, "job-1", 5).unwrap().status(), JobStatus::Running);
        tx.send(record(JobStatus::Success)).unwrap();
        drop(tx);
        for _ in 0..3 {
            let r = poll(cx, "job-1", 5).unwrap();
            assert_eq!((r.status(), r.lines.len()), (JobStatus::Success, 1));
            assert!(r.outcome.unwrap().message.is_empty());
        }
    }

    #[test]
    fn a_worker_that_vanishes_fails_the_job_once_and_stays_failed() {
        let cx = &Core::default();
        drop(live_with_channel(cx, "job-2"));
        for _ in 0..2 {
            let r = poll(cx, "job-2", 5).unwrap().outcome.unwrap();
            assert_eq!(r.status, JobStatus::Failed);
            assert_eq!(r.message, "compile worker lost");
        }
    }

    #[test]
    fn cancel_of_a_settled_job_keeps_nothing_to_cancel() {
        // The worker sent its record: there is nothing left to stop.
        let cx = &Core::default();
        cx.jobs().live.lock().unwrap().insert(
            "job-done".to_string(),
            LiveJob {
                cancel: CancelToken::new(),
                done: Arc::new(AtomicBool::new(true)),
                lines: Vec::new(),
                progress: Progress::default(),
                done_tx: None,
                done_rx: None,
                finished: None,
            },
        );
        assert_eq!(
            cancel(cx, "job-done").unwrap_err(),
            String::from("nothing to cancel")
        );
    }

    #[test]
    fn run_rejects_outside_root() {
        let cx = &Core::default();
        let dir = crate::test_scratch::dir("job");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let canon = dunce::canonicalize(&dir).unwrap();
        super::super::fs::grant_root(cx, "job-escape", &canon.to_string_lossy()).unwrap();
        assert!(run(cx, "nope", Utf8UnixPath::new("main.tex"), 5).is_err());
        for bad in crate::test_scratch::escapes() {
            assert!(
                run(cx, "job-escape", Utf8UnixPath::new(bad), 5).is_err(),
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
        assert_eq!(r.pdf_path, Some(String::from("/tmp/paper/out/main.pdf")));
        assert!(r.failure.is_none() && r.message.is_empty());
        let r = outcome_of(&o, Ok(&compiled(JobStatus::TimedOut)), 120);
        assert!(r.pdf_path.is_none());
        assert_eq!(r.failure, Some(CompileFailure::EngineError));
        assert!(r.message.contains("120s"));
        let r = outcome_of(&o, Ok(&compiled(JobStatus::Cancelled)), 120);
        assert_eq!((r.status, r.failure), (JobStatus::Cancelled, None));
        assert_eq!(r.message, "compile cancelled");
        let r = outcome_of(&o, Err(String::from("no engine")), 120);
        assert_eq!(r.failure, Some(CompileFailure::SpawnFailed));
        assert_eq!(r.message, "no engine");
    }

    #[test]
    fn unknown_jobs_fail() {
        let cx = &Core::default();
        assert!(poll(cx, "job-404", 10).is_err());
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

    /// Polls `job` until it finishes (30 s at most).
    fn settled(cx: &Core, job: &str) -> JobRecord {
        let t0 = std::time::Instant::now();
        let mut rec = poll(cx, job, 5).unwrap();
        while rec.outcome.is_none() && t0.elapsed() < std::time::Duration::from_secs(30) {
            std::thread::sleep(std::time::Duration::from_millis(50));
            rec = poll(cx, job, 5).unwrap();
        }
        rec
    }

    /// Compiles `main.tex` of `id` to the end.
    fn compile(cx: &Core, id: &str) -> JobRecord {
        let job = run(cx, id, Utf8UnixPath::new("main.tex"), 60).unwrap();
        settled(cx, &job)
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
        let job = run(cx, &id, Utf8UnixPath::new("main.tex"), 60).unwrap();
        // The poster child (the fake, hanging) has started.
        let started = root.join("fake-engine.count-render-posters");
        while !started.exists() && t0.elapsed() < std::time::Duration::from_secs(30) {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(started.exists(), "the worker reached its poster phase");
        assert_eq!(cancel(cx, &job).unwrap(), "cancelled");
        let rec = settled(cx, &job).outcome.unwrap();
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
        let rec = compile(cx, &id).outcome.unwrap();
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
        let outcome = rec.outcome.unwrap();
        assert_eq!(outcome.status, JobStatus::Success, "{:?}", rec.lines);
        assert_eq!(runs(&root, "render-posters"), 2, "nothing rendered");
        assert_eq!(
            runs(&root, "compile"),
            2,
            "the chart's key moved: one rerun"
        );
        assert!(
            outcome.papers.posters_failed.is_empty(),
            "{:?}",
            outcome.papers
        );
    }

    /// A core whose engine is the fake: each project's `fake-engine.jsonl`
    /// scripts it.
    fn fake_core() -> Core {
        Core::new(crate::CoreConfig {
            dirs: crate::Dirs::scratch(),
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

    const HANG: &str = r#"{"compile": [{"out": "started"}, {"hang": "pipes-open"}]}"#;

    /// Polls `job` until a line reads `text` (30 s at most), returning the
    /// record that first had it.
    fn until_line(cx: &Core, job: &str, text: &str) -> JobRecord {
        let t0 = std::time::Instant::now();
        let mut rec = poll(cx, job, 50).unwrap();
        while !rec.lines.iter().any(|l| l == text)
            && rec.outcome.is_none()
            && t0.elapsed() < std::time::Duration::from_secs(30)
        {
            std::thread::sleep(std::time::Duration::from_millis(20));
            rec = poll(cx, job, 50).unwrap();
        }
        rec
    }

    #[test]
    fn engine_lines_reach_the_job_while_it_runs() {
        let cx = &fake_core();
        let id = scripted(
            cx,
            "stream",
            r#"{"compile": [{"out": "first"}, {"err": "second"}, {"sleep_ms": 1500}, {"write": {"path": "{outdir}/main.pdf", "text": "%PDF"}}]}"#,
        );
        let job = run(cx, &id, Utf8UnixPath::new("main.tex"), 60).unwrap();
        let live = until_line(cx, &job, "second");
        assert_eq!(live.status(), JobStatus::Running, "{live:?}");
        assert!(live.lines.iter().any(|l| l == "first"), "{live:?}");
        let rec = settled(cx, &job).outcome.unwrap();
        assert!(rec.failure.is_none() && rec.pdf_path.is_some(), "{rec:?}");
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
            let rec = compile(cx, &id).outcome.unwrap();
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
        let job = run(cx, &id, Utf8UnixPath::new("main.tex"), 1).unwrap();
        let rec = settled(cx, &job);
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
        let job = run(cx, &id, Utf8UnixPath::new("main.tex"), 60).unwrap();
        until_line(cx, &job, "started");
        assert_eq!(cancel(cx, &job).unwrap(), "cancelled");
        let rec = settled(cx, &job).outcome.unwrap();
        assert_eq!(rec.status, JobStatus::Cancelled, "{rec:?}");
        assert_eq!(rec.message, "compile cancelled");
        assert!(
            t0.elapsed() < std::time::Duration::from_secs(10),
            "{:?}",
            t0.elapsed()
        );
    }
}
