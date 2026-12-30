//! `maleficium-engine convert`: latexml turns a main file into one HTML5
//! document, run as a killable child with the compile's discipline.
//!
//! The child runs under a timeout and dies when the caller's cancel token
//! fires, and a crash or hang costs the caller its article, never the editor.
//! It reads the TeX files of a compile ([`tex::ensure`]). Its stderr is noisy
//! and is only kept for the failure message; the conversion log is `--log`.
//!
//! Format dumps: the packaged engine finds `resources/dumps` in the app's
//! resource directory itself (`engine/src/session.rs`, `resource_dir`;
//! verified on Linux, where it is `<exe dir>/../lib/Maleficium/`). A debug
//! build has no resource directory (its engine is the copy beside
//! `target/debug/` or the one in `src-tauri/binaries/`), so it passes the dev
//! tree's `src-tauri/resources/dumps` as `--dumps`. A release build never does.

use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;

use crate::engine::EngineCfg;
use crate::proc::{self, CancelToken, ChildSpec, Ended, Stream};
use crate::tex::{self, Install};

/// How long one conversion may run before it is killed.
const TIMEOUT_SECS: u64 = 300;

const OUT: &str = "article.html";
const LOG: &str = "convert.log";
/// The folder the engine works in.
const SCRATCH: &str = "scratch";

/// One conversion.
pub struct ConvertSpec<'a> {
    pub engine: &'a EngineCfg,
    /// The folder of latexml bindings the engine reads beside its own.
    pub binding_dir: &'a Path,
    /// The main file, by its canonical path.
    pub input: &'a Path,
    /// An empty folder for the document and the log.
    pub out: &'a Path,
}

/// What one conversion produced.
#[derive(Debug, Clone)]
pub struct Conversion {
    /// The HTML document, or why there is none.
    pub html: Result<String, String>,
    /// The whole conversion log.
    pub log: String,
}

/// Convert `spec.input`, installing the TeX files first when they are not
/// there and telling `on` of it; `cancel` stops either.
pub fn run(
    spec: &ConvertSpec,
    cancel: &CancelToken,
    on: &mut dyn FnMut(Install<'_>),
) -> Conversion {
    match tex::ensure(spec.engine, cancel, on) {
        Ok(_in_use) => run_within(spec, Duration::from_secs(TIMEOUT_SECS), cancel),
        Err(why) => failed(why),
    }
}

fn failed(why: String) -> Conversion {
    Conversion {
        html: Err(why),
        log: String::new(),
    }
}

/// The conversion alone, killed after `deadline`.
fn run_within(spec: &ConvertSpec, deadline: Duration, cancel: &CancelToken) -> Conversion {
    let exe = match spec.engine.require_exe() {
        Ok(p) => p,
        Err(e) => return failed(e),
    };
    let mut reason = None;
    let ended = proc::run(&child(spec, exe), deadline, cancel, &mut |stream, line| {
        if stream == Stream::Stderr
            && let Some(why) = proc::error_line(line)
        {
            reason = Some(why);
        }
    });
    finish(ended, reason, spec.out)
}

/// The engine's run for one conversion.
fn child(spec: &ConvertSpec, exe: &Path) -> ChildSpec {
    let mut child = ChildSpec::new(exe, spec.input.parent().unwrap_or(Path::new(".")));
    child.args = vec![
        "convert".into(),
        spec.input.into(),
        "--out".into(),
        spec.out.join(OUT).into(),
        "--log".into(),
        spec.out.join(LOG).into(),
        "--binding-dir".into(),
        spec.binding_dir.into(),
        "--tex".into(),
        (&spec.engine.tex).into(),
        "--scratch".into(),
        spec.out.join(SCRATCH).into(),
    ];
    if let Some(d) = &spec.engine.dumps {
        child.args.extend([OsString::from("--dumps"), d.into()]);
    }
    child.precheck = spec.engine.precheck.clone();
    child
}

/// Read what a finished run left in `out`; `reason` is the engine's last
/// `error:` line.
fn finish(ended: Ended, reason: Option<String>, out: &Path) -> Conversion {
    let html = match ended {
        Ended::Exited(s) if s.success() => std::fs::read_to_string(out.join(OUT))
            .map_err(|e| format!("the converter wrote no article: {e}")),
        Ended::Exited(_) => Err(reason.unwrap_or_else(|| String::from("the converter failed"))),
        Ended::TimedOut => Err(format!(
            "the conversion took longer than {TIMEOUT_SECS}s and was stopped"
        )),
        Ended::Cancelled => Err(String::from("the conversion was cancelled")),
        Ended::SpawnFailed(e) => Err(e),
        Ended::Updated(_) => Err(String::from(proc::UPDATED)),
    };
    Conversion {
        html,
        log: std::fs::read_to_string(out.join(LOG)).unwrap_or_default(),
    }
}
