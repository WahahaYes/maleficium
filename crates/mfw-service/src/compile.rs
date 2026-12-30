//! What a compile does: the engine's run, the problems it found, and the
//! outputs it leaves.

use crate::jobs::{self, Job, JobStarted, Task};
use crate::session::SessionEvent;
use crate::{Actor, Service};
use mfw_papers::bundle::Export;
use mfw_papers::widgets;
use mfw_project::export::Refusal;
use mfw_project::outputs::{CompileOutcome, JobStatus, MainOutputs, Run, outputs_of};
use mfw_project::tex::{self, Install};
use mfw_project::{Project, RootId, engine, fs, structure};
use mfw_structure::{Diagnostic, Severity};
use serde::Serialize;
use ts_rs::TS;
use typed_path::{Utf8UnixPath, Utf8UnixPathBuf};

/// The most diagnostics told of a compile; the rest are counted.
const MAX_DIAGNOSTICS: usize = 100;

/// Start compiling `rel` of `root`. Refused once Maleficium or its engine was
/// replaced.
pub(crate) fn start(
    cx: &Service,
    root: RootId,
    rel: &Utf8UnixPath,
    actor: Actor,
) -> Result<JobStarted, String> {
    if cx.stale().is_some() {
        return Err(mfw_project::proc::UPDATED.to_owned());
    }
    let p = cx.project(root)?;
    let main = structure::main_of(&p, rel)?;
    let out = outputs_of(&p, &main)?;
    jobs::start(cx, &p, main, out, Task::Compile, actor)
}

/// Start exporting the last compile of `rel` of `root`.
pub(crate) fn start_export(
    cx: &Service,
    root: RootId,
    rel: &Utf8UnixPath,
    export: Export,
    actor: Actor,
) -> Result<JobStarted, Refusal> {
    let p = cx.project(root)?;
    let main = structure::main_of(&p, rel)?;
    export.check(&p)?;
    let out = outputs_of(&p, &main)?;
    Ok(jobs::start(cx, &p, main, out, Task::Export(export), actor)?)
}

/// Runs the engine for `job`, once it has the TeX files, and keeps what it left.
pub(crate) fn run(
    cx: &Service,
    p: &Project,
    job: &Job,
    on_install: &mut dyn FnMut(Install<'_>),
) -> CompileOutcome {
    let run = job.out.next();
    let mut outcome = attempt(cx, p, job, &run, on_install).unwrap_or_else(|why| {
        let (status, message) = job.stopped(why);
        CompileOutcome::new(status, message)
    });
    let polled = jobs::poll(cx, &job.id, 0, jobs::LINES_KEPT);
    let lines = polled.map(|p| p.lines).unwrap_or_default();
    if let Err(why) = job.out.keep(&run, &outcome, lines) {
        if outcome.status == JobStatus::Success {
            outcome = CompileOutcome::new(JobStatus::Failed, why);
        } else {
            let main = &job.main;
            let what = format!("How the compile of {main} ended is not recorded: {why}");
            cx.problem(Some(p.id()), what);
        }
    }
    left(cx, &job.out, outcome.status == JobStatus::Success);
    outcome
}

/// The engine's run into the folder of `run`, and the problems it found.
fn attempt(
    cx: &Service,
    p: &Project,
    job: &Job,
    run: &Run,
    on_install: &mut dyn FnMut(Install<'_>),
) -> Result<CompileOutcome, String> {
    let _in_use = tex::ensure(cx.engine(), &job.cancel, on_install)?;
    let print = &mut |line: &str| jobs::print(cx, &job.id, line);
    job.out.begin(run)?;
    let ran = engine::compile(&job.out, run, cx.dirs(), cx.engine(), &job.cancel, print)?;
    if ran.status == JobStatus::Cancelled {
        return Err("cancelled".to_owned());
    }
    let mut outcome = CompileOutcome::new(ran.status, String::new());
    if ran.status == JobStatus::Failed {
        outcome.missing = mfw_structure::missing_dependency(&ran.lines);
    }
    let missing = outcome.missing.as_ref().map(|m| m.file.as_str());
    let tex = &cx.engine().tex;
    let mut found = structure::diagnostics(p, &job.main, run, &ran.lines, tex, missing)?;
    if ran.status == JobStatus::Success {
        found.extend(of_widgets(p, &job.main, run));
        outcome.pdf_path = Some(run.pdf().to_string_lossy().into_owned());
    } else {
        outcome.message = why(&ran, &outcome, &found);
    }
    found.sort_by_key(|d| d.severity != Severity::Error);
    outcome.truncated = found.len().saturating_sub(MAX_DIAGNOSTICS);
    found.truncate(MAX_DIAGNOSTICS);
    outcome.diagnostics = found;
    Ok(outcome)
}

/// Why there is no new PDF, in a sentence that quotes only TeX's errors.
fn why(ran: &engine::Ran, outcome: &CompileOutcome, found: &[Diagnostic]) -> String {
    if ran.status == JobStatus::TimedOut {
        return format!("compile timed out after {} s", engine::TIMEOUT.as_secs());
    }
    if let Some(missing) = &outcome.missing {
        return missing.text();
    }
    match found.iter().find(|d| d.severity == Severity::Error) {
        Some(d) => match &d.path {
            Some(path) => format!("{} ({path}:{})", d.message, d.line),
            None => d.message.clone(),
        },
        None => ran.error().to_owned(),
    }
}

/// What there is to say of the widgets that a good run recorded, each at the line
/// its macro ends on. A record that does not read is one error.
fn of_widgets(p: &Project, main: &Utf8UnixPath, run: &Run) -> Vec<Diagnostic> {
    let on = |path: Utf8UnixPathBuf, line, message, severity| Diagnostic {
        path: Some(path),
        line,
        message,
        severity,
    };
    let paper = match widgets::read(run, main) {
        Ok(paper) => paper,
        Err(why) => return vec![on(main.to_owned(), 1, why, Severity::Error)],
    };
    let place = |id: &str| {
        let at = paper.widgets.iter().find(|w| w.id == id)?.at.as_ref()?;
        let path = match &at.file {
            None => main.to_owned(),
            Some(file) => fs::main_dir(main).join(file).normalize(),
        };
        Some((path, at.line))
    };
    let said = mfw_papers::diagnostics::of(p, &paper).into_iter();
    said.map(|w| {
        let (path, line) = place(&w.widget).unwrap_or_else(|| (main.to_owned(), 1));
        on(path, line, w.message, w.severity)
    })
    .collect()
}

/// Tell the clients which PDF the main file of `out` has now, in every open
/// project that holds it. A `new` one gets its page made there, but not in a
/// private session.
fn left(cx: &Service, out: &MainOutputs, new: bool) {
    let pdf_path = out.pdf_path();
    let open: Vec<_> = cx.projects().values().map(|o| o.project.clone()).collect();
    for p in open {
        let Ok(main) = fs::rel_to(p.root(), &out.main()) else {
            continue;
        };
        cx.bus().publish(&SessionEvent::OutputChanged {
            root_id: p.id(),
            main: main.clone(),
            pdf_path: pdf_path.clone(),
        });
        if new && cx.private().is_none() {
            let page = Export::Page { open: false };
            // necro-allow rust/swallowed-error: a page that cannot start here is made when someone asks for it
            let _ = start_export(cx, p.id(), &main, page, Actor::App);
        }
    }
}

/// Remove the outputs of `rel` and tell the clients. Refused while a job of it
/// that someone asked for is open.
pub(crate) fn clean(cx: &Service, root: RootId, rel: &Utf8UnixPath) -> Result<(), String> {
    let out = outputs_of(&cx.project(root)?, rel)?;
    let cleaned = cx.jobs().unless_open(&out, || out.clean());
    cleaned.ok_or_else(|| {
        format!("a compile or an export of {rel} is running: clean again when it has ended")
    })??;
    left(cx, &out, false);
    Ok(())
}

/// What the last compile of one main file left.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OutputInfo {
    /// The PDF of the last compile that succeeded; null without one. The next
    /// that succeeds removes the file.
    pub pdf_path: Option<String>,
    /// How the last compile ended; null before one.
    pub outcome: Option<CompileOutcome>,
    /// The last lines the engine printed, as many as were asked for.
    pub lines: Vec<String>,
}

pub(crate) fn output_info(
    cx: &Service,
    root: RootId,
    rel: &Utf8UnixPath,
    tail: usize,
) -> Result<OutputInfo, String> {
    let out = outputs_of(&cx.project(root)?, rel)?;
    let mut last = out.last()?;
    let before = last.lines.len().saturating_sub(tail);
    Ok(OutputInfo {
        pdf_path: out.pdf_path(),
        outcome: last.outcome,
        lines: last.lines.split_off(before),
    })
}
