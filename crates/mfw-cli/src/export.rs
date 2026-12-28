//! `export`: a headless one-shot compile, then a paper bundle. Never opens a window.

use std::ffi::OsString;
use std::fmt::Display;
use std::path::Path;
use std::process::ExitCode;

use anyhow::{anyhow, bail};
use mfw_papers::bundle::BundleProfile;
use mfw_project::export::check_overwrite;
use mfw_project::tex::{TexFiles, TexStep};
use mfw_service::api::{
    CompileStartParams, ExportAnswer, ExportBundleParams, JobPollParams, ProjectOpenParams,
    Request, Response,
};
use mfw_service::compile::JobOutcome;
use mfw_service::{Attached, ClientKind, JobStatus, Service, ServiceConfig};

/// How many of a failed compile's last lines are printed.
const FAILURE_LINES: usize = 15;

/// Runs `export` with the arguments after its name.
pub(crate) fn export_cli<'a>(
    mut args: impl Iterator<Item = &'a OsString>,
    config: ServiceConfig,
) -> anyhow::Result<ExitCode> {
    let Some(project_dir) = args.next() else {
        return usage_error("missing <project-dir>");
    };
    let mut main_rel = None;
    let mut out = None;
    let mut profile = BundleProfile::Folder;
    let mut overwrite = false;
    let mut deny_warnings = false;
    while let Some(arg) = args.next() {
        let arg = arg.to_string_lossy();
        let slot = match arg.as_ref() {
            "--main" => &mut main_rel,
            "--out" => &mut out,
            "--single-file" => {
                profile = BundleProfile::SingleFile;
                continue;
            }
            "--overwrite" => {
                overwrite = true;
                continue;
            }
            "--deny-warnings" => {
                deny_warnings = true;
                continue;
            }
            other => return usage_error(&format!("unknown argument: {other}")),
        };
        *slot = args.next();
        if slot.is_none() {
            return usage_error(&format!("{arg} requires a value"));
        }
    }
    let Some(main_rel) = main_rel else {
        return usage_error("--main is required");
    };
    let Some(out) = out else {
        return usage_error("--out is required");
    };

    let project_dir = Path::new(project_dir);
    if !project_dir.is_dir() {
        bail!(
            "project directory does not exist: {}",
            project_dir.display()
        );
    }
    let path = std::path::absolute(project_dir)?;
    let dest = std::path::absolute(out)?;

    let client = &Service::new(config).attach(ClientKind::Cli, "export");
    let open = Request::ProjectOpen(ProjectOpenParams {
        path: path.to_string_lossy().into_owned(),
    });
    let project = match client.call(open) {
        Ok(Response::ProjectOpen(project)) => project,
        Ok(other) => bail!("failed to grant project root: {other:?}"),
        Err(e) => bail!("failed to grant project root: {e}"),
    };

    let Some(main_rel) = main_rel.to_str() else {
        return usage_error("--main is not a UTF-8 path");
    };
    let bundle = ExportBundleParams {
        root_id: project.root_id,
        main_rel: match serde_json::from_value(main_rel.into()) {
            Ok(rel) => rel,
            Err(e) => return usage_error(&e.to_string()),
        },
        dest: dest.to_string_lossy().into_owned(),
        profile,
        overwrite,
    };
    // The export checks this too, but only after the compile.
    if check_overwrite(&dest, overwrite).is_err() {
        bail!(taken(dest.display()));
    }

    eprintln!("compiling {}", bundle.main_rel.as_str());
    let compile = Request::CompileStart(CompileStartParams {
        root_id: bundle.root_id,
        main_rel: Some(bundle.main_rel.clone()),
    });
    let (lines, compiled) =
        run_job(client, compile).map_err(|e| anyhow!("compile start failed: {e}"))?;
    if compiled.status() != JobStatus::Success {
        let log: Vec<_> = lines.iter().filter(|l| !l.starts_with("note:")).collect();
        for line in &log[log.len().saturating_sub(FAILURE_LINES)..] {
            eprintln!("{line}");
        }
        if let JobOutcome::Compile(o) = &compiled
            && (log.is_empty() || o.error_line.is_none())
        {
            eprintln!("{}", o.message);
        }
        return Ok(ExitCode::FAILURE);
    }
    eprintln!("compile succeeded");

    eprintln!("exporting bundle to {}", bundle.dest);
    let bundle = run_job(client, Request::ExportBundle(bundle))
        .and_then(|(_, outcome)| match outcome {
            JobOutcome::Export(o) => o.exported.ok_or(o.message),
            JobOutcome::Compile(o) => Err(o.message),
        })
        .map_err(|e| anyhow!("export failed: {e}"))?;
    for warning in &bundle.warnings {
        let kind = serde_json::to_value(warning.kind)?;
        eprintln!(
            "{}: {}",
            kind.as_str().unwrap_or("warning"),
            warning.message
        );
    }
    if deny_warnings && !bundle.warnings.is_empty() {
        return Ok(ExitCode::from(3));
    }
    eprintln!(
        "export succeeded: {} ({} bytes, {} widgets)",
        bundle.path, bundle.bytes, bundle.widgets
    );
    Ok(ExitCode::SUCCESS)
}

fn taken(dest: impl Display) -> String {
    format!("{dest} already exists: pass --overwrite to replace it")
}

/// Starts the job `start` asks for and waits for it to finish: every line it
/// printed, and its outcome.
fn run_job(client: &Attached, start: Request) -> Result<(Vec<String>, JobOutcome), String> {
    let response = client.call(start)?;
    if let Some(dest) = response.taken() {
        return Err(taken(dest));
    }
    let (Response::CompileStart(started) | Response::ExportBundle(ExportAnswer::Done(started))) =
        response
    else {
        return Err("the request starts no job".to_owned());
    };
    if let Some(install) = started.tex_install {
        let gb = install.download_bytes as f64 / 1e9;
        eprintln!("the TeX files are not on this computer: downloading {gb:.1} GB first");
    }
    let mut told = None;
    loop {
        let poll = Request::JobPoll(JobPollParams {
            job: started.job.clone(),
            wait_ms: Some(10_000),
            tail: None,
        });
        if let Response::JobPoll(record) = client.call(poll)? {
            if let Some(outcome) = record.outcome {
                return Ok((record.lines, outcome));
            }
            if let Some(at) = record.progress.tex_files.map(install_line)
                && told.as_ref() != Some(&at)
            {
                eprintln!("{at}");
                told = Some(at);
            }
        }
    }
}

/// Where an install is. It changes with the step and each tenth of it.
fn install_line(at: TexFiles) -> String {
    let step = match at.step {
        TexStep::Waiting => return "waiting for another install of the TeX files".to_owned(),
        TexStep::Download => "downloading",
        TexStep::Check => "checking",
        TexStep::Unpack => "unpacking",
    };
    let percent = at.done.saturating_mul(10) / at.total.max(1) * 10;
    format!("{step} the TeX files: {percent}%")
}

/// Prints the usage and `msg`; the exit code of a usage error.
fn usage_error(msg: &str) -> anyhow::Result<ExitCode> {
    eprintln!(
        "usage: maleficium export <project-dir> --main <rel-tex> --out <dest> [--single-file] [--overwrite] [--deny-warnings]"
    );
    eprintln!("error: {msg}");
    Ok(ExitCode::from(2))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_install_tells_its_step_and_each_tenth_of_it() {
        let line = |step, done, total| install_line(TexFiles { step, done, total });
        let (at, total) = (|n: u64| n * 1_000_000, 1_506_521_641);
        let download = |mb| line(TexStep::Download, at(mb), total);
        assert_eq!(download(610), "downloading the TeX files: 40%");
        assert_eq!(download(610), download(700));
        assert_ne!(download(700), download(800));
        assert_eq!(line(TexStep::Unpack, 5, 5), "unpacking the TeX files: 100%");
        assert!(line(TexStep::Waiting, 0, 0).starts_with("waiting"));
    }
}
