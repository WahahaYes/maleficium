//! `maleficium-engine convert`: latexml turns a main file into one HTML5
//! document, run as a killable child with the compile's discipline.
//!
//! The child runs under a timeout and dies when the caller's cancel token
//! fires, and a crash or hang costs the caller its article, never the editor.
//! The engine resolves every TeX file from the pinned bundle in the app-owned
//! cache, the one the compile filled. A conversion never fetches, so the child
//! always runs cached-only (`-C` and `MALEFICIUM_CACHED_ONLY=1`). Its stderr
//! is noisy and is only kept for the failure message; the conversion log is
//! `--log`.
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

/// How long one conversion may run before it is killed.
const TIMEOUT_SECS: u64 = 300;

const OUT: &str = "article.html";
const LOG: &str = "convert.log";

/// One conversion.
pub struct ConvertSpec<'a> {
    pub engine: &'a EngineCfg,
    /// The engine's cache, made if it is not there.
    pub cache: &'a Path,
    pub bundle_url: &'a str,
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

/// Convert `spec.input`; `cancel` stops it.
pub fn run(spec: &ConvertSpec, cancel: &CancelToken) -> Conversion {
    run_within(spec, Duration::from_secs(TIMEOUT_SECS), cancel)
}

/// [`run`], killed after `deadline`.
fn run_within(spec: &ConvertSpec, deadline: Duration, cancel: &CancelToken) -> Conversion {
    let failed = |why: String| Conversion {
        html: Err(why),
        log: String::new(),
    };
    let exe = match spec.engine.require_exe() {
        Ok(p) => p,
        Err(e) => return failed(e),
    };
    if let Err(e) = std::fs::create_dir_all(spec.cache) {
        return failed(format!("engine cache unreachable: {e}"));
    }
    let mut reason = None;
    let ended = proc::run(&child(spec, exe), deadline, cancel, &mut |stream, line| {
        if stream == Stream::Stderr
            && let Some(why) = line.strip_prefix("error:")
        {
            reason = Some(why.trim().to_string());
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
        "-b".into(),
        spec.bundle_url.into(),
        "--cache".into(),
        spec.cache.into(),
        "-C".into(),
    ];
    if let Some(d) = &spec.engine.dumps {
        child.args.extend([OsString::from("--dumps"), d.into()]);
    }
    child.env = vec![
        ("TECTONIC_CACHE_DIR".into(), spec.cache.into()),
        ("MALEFICIUM_CACHED_ONLY".into(), "1".into()),
    ];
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::process::ExitStatus;
    use std::time::Instant;

    fn spec<'a>(engine: &'a EngineCfg, input: &'a Path, out: &'a Path) -> ConvertSpec<'a> {
        ConvertSpec {
            engine,
            cache: Path::new("/c"),
            bundle_url: "https://example.org/b.tar",
            binding_dir: Path::new("/b"),
            input,
            out,
        }
    }

    #[test]
    fn the_run_is_cached_only_with_its_own_log_and_the_given_bundle() {
        let exe = Path::new("/e/maleficium-engine");
        let main = Path::new("/p/paper/main.tex");
        let cfg = EngineCfg {
            dumps: Some(PathBuf::from("/d")),
            ..Default::default()
        };
        let run = child(&spec(&cfg, main, Path::new("/w")), exe);
        assert_eq!(run.program, exe);
        assert_eq!(run.args[..2], ["convert", "/p/paper/main.tex"]);
        let after = |flag: &str| &run.args[run.args.iter().position(|a| a == flag).unwrap() + 1];
        assert_eq!(
            after("--out"),
            Path::new("/w").join("article.html").as_os_str()
        );
        assert_eq!(
            after("--log"),
            Path::new("/w").join("convert.log").as_os_str()
        );
        assert_eq!(after("--binding-dir"), "/b");
        assert_eq!(after("-b"), "https://example.org/b.tar");
        assert_eq!(after("--cache"), "/c");
        assert_eq!(after("--dumps"), "/d");
        assert!(run.args.iter().any(|a| a == "-C"));
        assert_eq!(
            run.env,
            [
                ("TECTONIC_CACHE_DIR".into(), "/c".into()),
                ("MALEFICIUM_CACHED_ONLY".into(), "1".into())
            ]
        );
        assert_eq!(run.cwd, Path::new("/p/paper"));
        let bare = child(&spec(&EngineCfg::default(), main, Path::new("/w")), exe);
        assert!(!bare.args.iter().any(|a| a == "--dumps"));
    }

    /// Runs `script` as the fake engine's conversion in a new folder `name`.
    fn scripted(name: &str, script: &str, deadline: Duration) -> Conversion {
        let paper = crate::test_scratch::dir(&format!("convert-{name}"));
        let _ = std::fs::remove_dir_all(&paper);
        let out = paper.join("work");
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(paper.join("fake-engine.jsonl"), script).unwrap();
        let engine = EngineCfg {
            exe: Some(crate::testing::fake_engine()),
            ..Default::default()
        };
        let (main, cache) = (paper.join("main.tex"), paper.join("cache"));
        let spec = ConvertSpec {
            cache: &cache,
            ..spec(&engine, &main, &out)
        };
        run_within(&spec, deadline, &CancelToken::new())
    }

    #[test]
    fn a_hung_conversion_is_killed_at_the_deadline() {
        let t = Instant::now();
        let hang = r#"{"convert": [{"hang": "pipes-open"}]}"#;
        let c = scripted("hang", hang, Duration::from_secs(1));
        assert!(c.html.unwrap_err().contains("was stopped"));
        assert!(t.elapsed().as_secs() < 10);
    }

    #[test]
    fn a_crash_is_an_error_with_the_engines_reason_and_keeps_the_log() {
        let deadline = Duration::from_secs(60);
        let c = scripted(
            "crash",
            r#"{"convert": [{"write": {"path": "{log}", "text": "Fatal:boom it broke\n"}}, {"err": "noise"}, {"err": "error: conversion failed (Status:conversion:3)"}, {"exit": 1}]}"#,
            deadline,
        );
        assert_eq!(
            c.html.unwrap_err(),
            "conversion failed (Status:conversion:3)"
        );
        assert_eq!(c.log, "Fatal:boom it broke\n");
        let aborted = scripted("abort", r#"{"convert": [{"abort": true}]}"#, deadline);
        assert!(aborted.html.is_err(), "a crash is a failure, not a hang");
    }

    #[test]
    fn a_success_reads_the_article_and_a_missing_one_is_an_error() {
        let w = &crate::test_scratch::dir("convert-ok");
        let _ = std::fs::remove_dir_all(w);
        std::fs::create_dir_all(w).unwrap();
        std::fs::write(w.join(OUT), "<!doctype html><p>x</p>").unwrap();
        std::fs::write(w.join(LOG), "Status:conversion:1\nWarning:a\n").unwrap();
        let c = finish(Ended::Exited(ExitStatus::default()), None, w);
        assert_eq!(c.html.unwrap(), "<!doctype html><p>x</p>");
        assert_eq!(c.log, "Status:conversion:1\nWarning:a\n");
        std::fs::remove_file(w.join(OUT)).unwrap();
        let why = |ended| finish(ended, None, w).html.unwrap_err();
        assert!(why(Ended::Exited(ExitStatus::default())).contains("no article"));
        assert!(why(Ended::TimedOut).contains("300s"));
        assert!(why(Ended::Cancelled).contains("cancelled"));
    }
}
