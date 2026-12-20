//! `maleficium-engine convert`: latexml turns the main file into one HTML5
//! document, run as a killable child with the compile's discipline.
//!
//! The child runs under a timeout, Cancel ([`cancel`]) and the app's exit
//! hook ([`shutdown`]) reach it through the registry on [`Core`], and a crash
//! or hang costs the export its article, never the editor. The engine
//! resolves every TeX file from the pinned bundle in the app-owned cache, the
//! one the compile filled. An export never fetches, so the child always runs
//! cached-only (`-C` and `MALEFICIUM_CACHED_ONLY=1`). Its stderr is noisy and
//! is only kept for the failure message; the conversion log is `--log`.
//! The binding for `maleficium-interactive` ([`binding_bytes`]) is written
//! into the work dir and passed as `--binding-dir`.
//!
//! Format dumps: the packaged engine finds `resources/dumps` in the app's
//! resource directory itself (`engine/src/session.rs`, `resource_dir`;
//! verified on Linux, where it is `<exe dir>/../lib/Maleficium/`). A debug
//! build has no resource directory (its engine is the copy beside
//! `target/debug/` or the one in `src-tauri/binaries/`), so it passes the dev
//! tree's `src-tauri/resources/dumps` as `--dumps`. A release build never does.

use crate::compile::JobStatus;
use crate::proc::{self, CancelToken, ChildSpec, Ended, Stream};
use crate::{Core, EngineCfg};

use std::ffi::OsString;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How long one conversion may run before it is killed.
pub const CONVERT_TIMEOUT_SECS: u64 = 300;

/// What one conversion produced.
#[derive(Debug, Clone)]
pub struct Conversion {
    /// The HTML document, or why there is none.
    pub html: Result<String, String>,
    /// The `Error:` and `Fatal:` lines of the conversion log, in order.
    pub errors: Vec<String>,
    /// The whole conversion log: its summary names undefined macros and
    /// missing files (`N undefined macros[\a, \b]`, `N missing files[x.sty]`)
    /// the detail lines above may not carry.
    pub log: String,
}

/// Turns a main file into HTML. The product path is [`Engine`]; a test
/// installs its own with [`Core::set_converter`].
pub trait Converter: Send + Sync {
    /// Convert `main` (a canonical `.tex` path), writing anything the
    /// converter needs under `work`, an empty app-owned scratch directory.
    fn convert(&self, cx: &Core, main: &Path, work: &Path) -> Conversion;
}

/// The bundled `maleficium-engine`.
pub struct Engine;

/// The converter exports use: the one a test installed, else [`Engine`].
pub fn converter(cx: &Core) -> Arc<dyn Converter> {
    cx.converter().unwrap_or_else(|| Arc::new(Engine))
}

/// The running conversions' cancel tokens, so Cancel and exit reach them.
#[derive(Default)]
pub(crate) struct Running {
    live: Mutex<Vec<(u64, CancelToken)>>,
    next: AtomicU64,
}

/// Cancel every running conversion; the export it belongs to reads as
/// cancelled.
pub fn cancel(cx: &Core) -> Result<String, String> {
    let live = cx
        .converts()
        .live
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if live.is_empty() {
        return Err(String::from("no conversion is running"));
    }
    for (_, token) in live.iter() {
        token.cancel();
    }
    Ok(String::from("cancelled"))
}

/// The exit hook: cancel every running conversion and give each a second
/// to kill its child.
pub fn shutdown(cx: &Core) {
    // necro-allow rust/swallowed-error: cancel's only error is that no conversion is running, which leaves nothing to shut down
    let _ = cancel(cx);
    let until = Instant::now() + Duration::from_secs(1);
    let running = || {
        !cx.converts()
            .live
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty()
    };
    while running() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
    }
}

const OUT: &str = "article.html";
const LOG: &str = "convert.log";
/// The work dir's subdirectory passed as `--binding-dir`.
const BINDINGS: &str = "bindings";
const BINDING: &str = "maleficium-interactive.sty.rhai";

/// The latexml binding of `maleficium-interactive.sty`.
fn binding_bytes() -> &'static [u8] {
    include_bytes!("../../../../embed-runtime/tex/maleficium-interactive.sty.rhai")
}

impl Converter for Engine {
    fn convert(&self, cx: &Core, main: &Path, work: &Path) -> Conversion {
        convert_within(cx, main, work, Duration::from_secs(CONVERT_TIMEOUT_SECS))
    }
}

/// Run the engine's conversion of `main` into `work`, killed after
/// `deadline` or on [`cancel`].
fn convert_within(cx: &Core, main: &Path, work: &Path, deadline: Duration) -> Conversion {
    let failed = |why: String| Conversion {
        html: Err(why),
        errors: Vec::new(),
        log: String::new(),
    };
    let cfg = cx.engine();
    let engine = match cfg.require_exe() {
        Ok(p) => p,
        Err(e) => return failed(e),
    };
    let cache = crate::engine::cache_dir(cx.dirs());
    if let Err(e) = std::fs::create_dir_all(&cache) {
        return failed(format!("engine cache unreachable: {e}"));
    }
    let bindings = work.join(BINDINGS);
    if let Err(e) = std::fs::create_dir_all(&bindings)
        .and_then(|()| std::fs::write(bindings.join(BINDING), binding_bytes()))
    {
        return failed(format!("cannot write the converter binding: {e}"));
    }
    let reg = cx.converts();
    let id = reg.next.fetch_add(1, Ordering::Relaxed);
    let token = CancelToken::new();
    reg.live
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push((id, token.clone()));
    let mut reason = None;
    let ended = proc::run(
        &spec(engine, main, work, &cache, cfg),
        deadline,
        &token,
        &mut |stream, line| {
            if stream == Stream::Stderr
                && let Some(why) = line.strip_prefix("error:")
            {
                reason = Some(why.trim().to_string());
            }
            ControlFlow::Continue(())
        },
    );
    reg.live
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .retain(|(i, _)| *i != id);
    let status = match ended {
        Ended::Exited(s) if s.success() => JobStatus::Success,
        Ended::Exited(_) => JobStatus::Failed,
        Ended::TimedOut => JobStatus::TimedOut,
        Ended::Cancelled | Ended::Stopped => JobStatus::Cancelled,
        Ended::SpawnFailed(e) => return failed(e),
        Ended::Updated(_) => return failed(String::from(proc::UPDATED)),
    };
    finish(status, reason, work)
}

/// The engine's run for one conversion.
fn spec(engine: &Path, main: &Path, work: &Path, cache: &Path, cfg: &EngineCfg) -> ChildSpec {
    let mut spec = ChildSpec::new(engine, main.parent().unwrap_or(Path::new(".")));
    spec.args = vec![
        "convert".into(),
        main.into(),
        "--out".into(),
        work.join(OUT).into(),
        "--log".into(),
        work.join(LOG).into(),
        "--binding-dir".into(),
        work.join(BINDINGS).into(),
        "-b".into(),
        crate::engine::BUNDLE_URL.into(),
        "--cache".into(),
        cache.into(),
        "-C".into(),
    ];
    if let Some(d) = &cfg.dumps {
        spec.args.extend([OsString::from("--dumps"), d.into()]);
    }
    spec.env = vec![
        ("TECTONIC_CACHE_DIR".into(), cache.into()),
        ("MALEFICIUM_CACHED_ONLY".into(), "1".into()),
    ];
    spec.precheck = cfg.precheck.clone();
    spec
}

/// The dev tree's dumps in a debug build, where the engine has no resource
/// directory to find them in; `None` in a release build.
pub(crate) fn dev_dumps() -> Option<PathBuf> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let tree = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    dunce::canonicalize(tree.join("resources").join("dumps")).ok()
}

/// Read what a finished run left in `work`; `reason` is the engine's last
/// `error:` line.
fn finish(status: JobStatus, reason: Option<String>, work: &Path) -> Conversion {
    let log = std::fs::read_to_string(work.join(LOG)).unwrap_or_default();
    let errors = log_errors(&log);
    let html = match status {
        JobStatus::Success => std::fs::read_to_string(work.join(OUT))
            .map_err(|e| format!("the converter wrote no article: {e}")),
        JobStatus::TimedOut => Err(format!(
            "the conversion took longer than {CONVERT_TIMEOUT_SECS}s and was stopped"
        )),
        JobStatus::Cancelled | JobStatus::Running => {
            Err(String::from("the conversion was cancelled"))
        }
        JobStatus::Failed => Err(reason.unwrap_or_else(|| String::from("the converter failed"))),
    };
    Conversion { html, errors, log }
}

/// The error lines of a conversion log: latexml writes one `Error:` or
/// `Fatal:` line per problem (an undefined macro is `Error:undefined:\foo`).
pub fn log_errors(log: &str) -> Vec<String> {
    log.lines()
        .filter(|l| l.starts_with("Error:") || l.starts_with("Fatal:"))
        .map(|l| l.trim().to_string())
        .collect()
}

/// The undefined macros a conversion log names, grouped with the spots each
/// one owns: one spot per `Error:undefined:\foo` detail line, merged with the
/// summary's `N undefined macros[\foo, \bar]` names (the pinned engine's log
/// carries the summary but no detail lines). Most spots first, ties by name;
/// a summary-only macro has no spot count.
pub fn undefined_from_log(log: &str) -> Vec<super::article::UndefinedMacro> {
    use std::collections::BTreeMap;
    let mut spots: BTreeMap<String, usize> = BTreeMap::new();
    for line in log.lines() {
        if let Some(rest) = line.strip_prefix("Error:undefined:") {
            let name = rest.split_whitespace().next().unwrap_or_default();
            if !name.is_empty() {
                *spots.entry(name.to_string()).or_default() += 1;
            }
        }
    }
    for name in summary_list(log, "undefined macro", "undefined macros") {
        spots.entry(name).or_default();
    }
    let mut groups: Vec<super::article::UndefinedMacro> = spots
        .into_iter()
        .map(|(name, spots)| super::article::UndefinedMacro { name, spots })
        .collect();
    groups.sort_by(|a, b| b.spots.cmp(&a.spots).then(a.name.cmp(&b.name)));
    groups
}

/// The files a conversion log says the bundle lacks: the summary's
/// `N missing files[x.sty]` names plus `Warning:missing_file:x.sty` lines,
/// first mention order, deduplicated.
pub fn missing_from_log(log: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in summary_list(log, "missing file", "missing files") {
        if !out.contains(&name) {
            out.push(name);
        }
    }
    for line in log.lines() {
        if let Some(rest) = line.strip_prefix("Warning:missing_file:") {
            let name = rest.split_whitespace().next().unwrap_or_default();
            if !name.is_empty() && !out.contains(&name.to_string()) {
                out.push(name.to_string());
            }
        }
    }
    out
}

/// The bracketed names of a `N <singular>[a, b]` / `N <plural>[a, b]`
/// summary fragment, in order.
fn summary_list(log: &str, singular: &str, plural: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in log.lines() {
        for kind in [singular, plural] {
            let mut rest = line;
            while let Some(at) = rest.find(kind) {
                rest = &rest[at + kind.len()..];
                let bracket = rest.trim_start();
                if let Some(inner) = bracket.strip_prefix('[')
                    && let Some(end) = inner.find(']')
                {
                    for name in inner[..end].split(',') {
                        let name = name.trim().to_string();
                        if !name.is_empty() && !out.contains(&name) {
                            out.push(name);
                        }
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_run_is_cached_only_with_its_own_log_and_the_pinned_bundle() {
        let exe = Path::new("/e/maleficium-engine");
        let main = Path::new("/p/paper/main.tex");
        let cfg = EngineCfg {
            dumps: Some(PathBuf::from("/d")),
            ..Default::default()
        };
        let spec = spec(exe, main, Path::new("/w"), Path::new("/c"), &cfg);
        assert_eq!(spec.program, exe);
        assert_eq!(spec.args[..2], ["convert", "/p/paper/main.tex"]);
        let after = |flag: &str| &spec.args[spec.args.iter().position(|a| a == flag).unwrap() + 1];
        assert_eq!(
            after("--out"),
            Path::new("/w").join("article.html").as_os_str()
        );
        assert_eq!(
            after("--log"),
            Path::new("/w").join("convert.log").as_os_str()
        );
        assert_eq!(
            after("--binding-dir"),
            Path::new("/w").join("bindings").as_os_str()
        );
        assert_eq!(after("-b"), crate::engine::BUNDLE_URL);
        assert_eq!(after("--cache"), "/c");
        assert_eq!(after("--dumps"), "/d");
        assert!(spec.args.iter().any(|a| a == "-C"));
        assert_eq!(
            spec.env,
            [
                ("TECTONIC_CACHE_DIR".into(), "/c".into()),
                ("MALEFICIUM_CACHED_ONLY".into(), "1".into())
            ]
        );
        assert_eq!(spec.cwd, Path::new("/p/paper"));
        let bare = super::spec(
            exe,
            main,
            Path::new("/w"),
            Path::new("/c"),
            &EngineCfg::default(),
        );
        assert!(!bare.args.iter().any(|a| a == "--dumps"));
    }

    #[test]
    fn a_debug_build_gets_the_dev_dumps_wherever_its_engine_sits() {
        // The dev app's engine is the copy beside target/debug, not the one
        // in src-tauri/binaries: the dumps must not depend on where it is.
        let tree = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        if tree.join("resources").join("dumps").is_dir() {
            let d = dev_dumps().expect("a debug build passes the dev dumps");
            assert!(d.ends_with("resources/dumps") && d.is_dir());
        }
        assert_eq!(dev_dumps().is_none(), !cfg!(debug_assertions));
    }

    #[test]
    fn log_errors_keep_errors_and_fatals_only() {
        let log = "Status:conversion:2\nWarning:missing_file:x.sty\nError:undefined:\\foo The token \\foo is not defined\nInfo:x\nFatal:timeout:1 bye\n";
        assert_eq!(
            log_errors(log),
            [
                "Error:undefined:\\foo The token \\foo is not defined",
                "Fatal:timeout:1 bye"
            ]
        );
    }

    fn undefined_names(groups: &[super::super::article::UndefinedMacro]) -> Vec<(&str, usize)> {
        groups.iter().map(|g| (g.name.as_str(), g.spots)).collect()
    }

    #[test]
    fn undefined_detail_lines_group_by_macro_with_spots() {
        let log = "Error:undefined:\\ff The token \\ff is not defined\nError:undefined:\\ff The token \\ff is not defined\nError:undefined:\\eolang The token \\eolang is not defined\n";
        assert_eq!(
            undefined_names(&undefined_from_log(log)),
            [("\\ff", 2), ("\\eolang", 1)]
        );
    }

    #[test]
    fn the_pinned_engine_summary_names_macros_without_detail_lines() {
        // Verbatim from converting the origin paper (e2e/fixtures/vendored/
        // on-the-origin-of-objects): its log carries the summary only.
        let log = "3 warnings; 1 error; 1 undefined macro[\\eolang]\nConversion complete: 3 warnings; 1 error; 1 undefined macro[\\eolang]\n";
        assert_eq!(undefined_names(&undefined_from_log(log)), [("\\eolang", 0)]);
        let plural = "4 errors; 4 undefined macros[\\eolang, \\ff, \\lst, \\normalem]\n";
        assert_eq!(
            undefined_names(&undefined_from_log(plural)),
            [
                ("\\eolang", 0),
                ("\\ff", 0),
                ("\\lst", 0),
                ("\\normalem", 0)
            ]
        );
        // Detail lines and the summary merge: lines own the spot counts.
        let both = format!("Error:undefined:\\ff The token \\ff is not defined\n{plural}");
        assert_eq!(
            undefined_names(&undefined_from_log(&both)),
            [
                ("\\ff", 1),
                ("\\eolang", 0),
                ("\\lst", 0),
                ("\\normalem", 0)
            ]
        );
    }

    #[test]
    fn missing_files_come_from_the_summary_and_missing_file_warnings() {
        let log = "1 warning; 2 missing files[eolang.sty, to-be-determined.sty]\nWarning:missing_file:minted.sty cannot find it\n";
        assert_eq!(
            missing_from_log(log),
            ["eolang.sty", "to-be-determined.sty", "minted.sty"]
        );
        assert!(missing_from_log("No obvious problems\n").is_empty());
    }

    fn work(name: &str) -> PathBuf {
        let d = crate::test_scratch::dir(&format!("convert-{name}"));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A core whose engine is the fake, and a paper folder (with its main
    /// file and work dir) whose conversions play `script`.
    fn scripted(name: &str, script: &str) -> (Core, PathBuf, PathBuf) {
        let cx = Core::new(crate::CoreConfig {
            dirs: crate::Dirs::scratch(),
            engine: EngineCfg {
                exe: Some(crate::testing::fake_engine()),
                ..Default::default()
            },
            poster_exe: None,
        });
        let paper = work(name);
        std::fs::write(paper.join("fake-engine.jsonl"), script).unwrap();
        let w = paper.join("work");
        std::fs::create_dir_all(&w).unwrap();
        (cx, paper.join("main.tex"), w)
    }

    const HANG: &str = r#"{"convert": [{"hang": "pipes-open"}]}"#;

    #[test]
    fn a_hung_conversion_is_killed_at_the_deadline() {
        let (cx, main, w) = scripted("hang", HANG);
        let t = Instant::now();
        let c = convert_within(&cx, &main, &w, Duration::from_secs(1));
        assert!(c.html.unwrap_err().contains("was stopped"));
        assert!(t.elapsed().as_secs() < 10);
        assert!(cx.converts().live.lock().unwrap().is_empty());
    }

    #[test]
    fn cancel_reaches_a_running_conversion() {
        let (cx, main, w) = scripted("cancel", HANG);
        assert!(cancel(&cx).is_err(), "nothing runs yet");
        let c2 = cx.clone();
        let h = std::thread::spawn(move || Engine.convert(&c2, &main, &w));
        let t = Instant::now();
        while cx.converts().live.lock().unwrap().is_empty() {
            assert!(
                t.elapsed().as_secs() < 10,
                "the conversion never registered"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(cancel(&cx).unwrap(), "cancelled");
        assert!(h.join().unwrap().html.unwrap_err().contains("cancelled"));
        assert!(t.elapsed().as_secs() < 10);
    }

    #[test]
    fn a_crash_is_an_error_with_the_engines_reason_and_the_log_errors() {
        let (cx, main, w) = scripted(
            "crash",
            concat!(
                r#"{"convert": [{"write": {"path": "{log}", "text": "Status:conversion:3\nFatal:boom it broke\n"}}, {"err": "noise"}, {"err": "error: conversion failed (Status:conversion:3)"}, {"exit": 1}]}"#,
                "\n",
                r#"{"convert": [{"abort": true}]}"#,
            ),
        );
        let c = Engine.convert(&cx, &main, &w);
        assert_eq!(
            c.html.unwrap_err(),
            "conversion failed (Status:conversion:3)"
        );
        assert_eq!(c.errors, ["Fatal:boom it broke"]);
        let binding = std::fs::read(w.join("bindings").join(BINDING)).unwrap();
        assert_eq!(binding, binding_bytes());
        assert!(
            Engine.convert(&cx, &main, &w).html.is_err(),
            "a crash is a failure, not a hang"
        );
    }

    #[test]
    fn a_success_reads_the_article_and_a_missing_one_is_an_error() {
        let w = work("ok");
        std::fs::write(w.join(OUT), "<!doctype html><p>x</p>").unwrap();
        std::fs::write(w.join(LOG), "Status:conversion:1\nWarning:a\n").unwrap();
        let c = finish(JobStatus::Success, None, &w);
        assert_eq!(c.html.unwrap(), "<!doctype html><p>x</p>");
        assert!(c.errors.is_empty());
        std::fs::remove_file(w.join(OUT)).unwrap();
        assert!(finish(JobStatus::Success, None, &w).html.is_err());
        assert!(
            finish(JobStatus::TimedOut, None, &w)
                .html
                .unwrap_err()
                .contains("300s")
        );
        assert!(
            finish(JobStatus::Cancelled, None, &w)
                .html
                .unwrap_err()
                .contains("cancelled")
        );
    }
}
