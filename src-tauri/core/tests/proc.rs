//! The child runner against the fake engine: deadlines with the pipes held
//! open, tree kill, cancel, and the stale-install precheck.

use maleficium_core::proc::{self, CancelToken, ChildSpec, Ended, Identity, Stream};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const FAKE: &str = env!("CARGO_BIN_EXE_fake-engine");
const GRACE: Duration = Duration::from_secs(2);

/// An empty folder for one test.
fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("proc")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A `compile` run of the fake playing `steps`, logging to `dir/log`.
fn spec(dir: &Path, program: &Path, steps: &str) -> ChildSpec {
    let script = dir.join("script.jsonl");
    std::fs::write(&script, format!("{{\"compile\": {steps}}}\n")).unwrap();
    let mut spec = ChildSpec::new(program, dir);
    spec.args = vec!["compile".into(), "main.tex".into()];
    spec.env = vec![
        ("FAKE_ENGINE_SCRIPT".into(), script.into()),
        ("FAKE_ENGINE_LOG".into(), dir.join("log").into()),
    ];
    spec
}

/// Run `spec` and collect its lines.
fn run(
    spec: &ChildSpec,
    deadline: Duration,
    cancel: &CancelToken,
) -> (Ended, Vec<(Stream, String)>) {
    let mut lines = Vec::new();
    let ended = proc::run(spec, deadline, cancel, &mut |s, l| {
        lines.push((s, l.to_string()));
        ControlFlow::Continue(())
    });
    (ended, lines)
}

#[test]
fn a_run_streams_both_pipes_feeds_stdin_and_reports_the_exit() {
    let dir = scratch("stream");
    let mut spec = spec(
        &dir,
        Path::new(FAKE),
        r#"[{"out": "one"}, {"err": "two"}, {"error": "no poster"}, {"exit": 3}]"#,
    );
    spec.stdin = Some(b"{\"widget\": \"w\"}\n".to_vec());
    let (ended, lines) = run(&spec, Duration::from_secs(20), &CancelToken::new());
    let Ended::Exited(status) = ended else {
        panic!("{ended:?}");
    };
    assert_eq!(status.code(), Some(3));
    let on = |stream| -> Vec<&str> {
        lines
            .iter()
            .filter(|(s, _)| *s == stream)
            .map(|(_, l)| l.as_str())
            .collect()
    };
    assert_eq!(on(Stream::Stderr), ["two"]);
    let out = on(Stream::Stdout);
    assert_eq!(out[0], "one");
    let answer: serde_json::Value = serde_json::from_str(out[1]).unwrap();
    assert_eq!(
        answer,
        serde_json::json!({"widget": "w", "error": {"cause": "crashed", "message": "no poster"}})
    );
}

#[test]
fn a_hang_with_the_pipes_open_or_nonstop_output_times_out_within_the_deadline_and_grace() {
    let dir = scratch("pipes-open");
    let hang = spec(
        &dir,
        Path::new(FAKE),
        r#"[{"out": "started"}, {"hang": "pipes-open"}]"#,
    );
    let deadline = Duration::from_secs(1);
    let start = Instant::now();
    let (ended, lines) = run(&hang, deadline, &CancelToken::new());
    assert_eq!(ended, Ended::TimedOut);
    assert!(start.elapsed() < deadline + GRACE, "{:?}", start.elapsed());
    assert_eq!(lines, vec![(Stream::Stdout, "started".to_string())]);

    // A writer faster than the caller: the checks still run each tick. The
    // longer deadline lets a cold fake start writing before it passes.
    let dir = scratch("spam");
    let spam = spec(&dir, Path::new(FAKE), r#"[{"spam": "more"}]"#);
    let deadline = Duration::from_secs(3);
    let start = Instant::now();
    let mut seen = 0u64;
    let ended = proc::run(&spam, deadline, &CancelToken::new(), &mut |_, _| {
        seen += 1;
        let t = Instant::now();
        while t.elapsed() < Duration::from_micros(10) {}
        ControlFlow::Continue(())
    });
    assert_eq!(ended, Ended::TimedOut);
    assert!(start.elapsed() < deadline + GRACE, "{:?}", start.elapsed());
    assert!(seen > 0);
}

#[test]
fn a_hang_with_the_pipes_closed_times_out() {
    let dir = scratch("pipes-closed");
    let spec = spec(&dir, Path::new(FAKE), r#"[{"hang": "pipes-closed"}]"#);
    let deadline = Duration::from_secs(1);
    let start = Instant::now();
    let (ended, _) = run(&spec, deadline, &CancelToken::new());
    assert_eq!(ended, Ended::TimedOut);
    assert!(start.elapsed() < deadline + GRACE, "{:?}", start.elapsed());
}

#[test]
fn a_timeout_kills_the_grandchild_holding_the_pipes() {
    let dir = scratch("holder");
    let spec = spec(
        &dir,
        Path::new(FAKE),
        r#"[{"spawn_holder": true}, {"hang": "pipes-open"}]"#,
    );
    let deadline = Duration::from_secs(1);
    let start = Instant::now();
    let (ended, lines) = run(&spec, deadline, &CancelToken::new());
    assert_eq!(ended, Ended::TimedOut);
    assert!(start.elapsed() < deadline + GRACE, "{:?}", start.elapsed());
    let pid: u32 = lines
        .iter()
        .find_map(|(_, l)| l.strip_prefix("holder "))
        .expect("the fake names its holder")
        .parse()
        .unwrap();
    assert_gone(pid);
}

/// A caller that has what it needs breaks: the run kills the tree at once,
/// though the child would keep running until the deadline.
#[test]
fn a_break_kills_the_tree_and_ends_the_run_as_stopped() {
    let dir = scratch("break");
    let spec = spec(
        &dir,
        Path::new(FAKE),
        r#"[{"spawn_holder": true}, {"hang": "pipes-open"}]"#,
    );
    let start = Instant::now();
    let mut holder = None;
    let ended = proc::run(
        &spec,
        Duration::from_secs(60),
        &CancelToken::new(),
        &mut |_, l| {
            holder = l
                .strip_prefix("holder ")
                .and_then(|p| p.parse::<u32>().ok());
            if holder.is_some() {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        },
    );
    assert_eq!(ended, Ended::Stopped);
    assert!(start.elapsed() < GRACE, "{:?}", start.elapsed());
    assert_gone(holder.expect("the fake names its holder"));
}

/// Wait out the grace for `pid` to die.
fn assert_gone(pid: u32) {
    let gone_by = Instant::now() + GRACE;
    while alive(pid) {
        assert!(
            Instant::now() < gone_by,
            "holder {pid} outlived the tree kill"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_cancel_ends_the_run_as_cancelled() {
    let dir = scratch("cancel");
    let spec = spec(&dir, Path::new(FAKE), r#"[{"sleep_ms": 60000}]"#);
    let cancel = CancelToken::new();
    let remote = cancel.clone();
    let canceller = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        remote.cancel();
    });
    let start = Instant::now();
    let (ended, _) = run(&spec, Duration::from_secs(60), &cancel);
    canceller.join().unwrap();
    assert_eq!(ended, Ended::Cancelled);
    assert!(
        start.elapsed() < GRACE + Duration::from_secs(1),
        "{:?}",
        start.elapsed()
    );
}

#[test]
fn a_replaced_engine_gives_updated_and_spawns_nothing() {
    let dir = scratch("updated");
    let engine = dir.join(format!("engine{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(FAKE, &engine).unwrap();
    let identity = Identity::record(&[&engine]);
    assert_eq!(identity.changed(), None);
    // An install renames a new file over the old one.
    let next = dir.join("next");
    std::fs::copy(FAKE, &next).unwrap();
    std::fs::OpenOptions::new()
        .write(true)
        .open(&next)
        .unwrap()
        .set_len(std::fs::metadata(FAKE).unwrap().len() + 1)
        .unwrap();
    std::fs::rename(&next, &engine).unwrap();
    let mut spec = spec(&dir, &engine, r#"[{"out": "ran"}]"#);
    spec.precheck = Some(Arc::new(move || identity.changed()));
    let (ended, lines) = run(&spec, Duration::from_secs(20), &CancelToken::new());
    assert_eq!(ended, Ended::Updated(engine));
    assert!(lines.is_empty());
    assert!(!dir.join("log").exists(), "the fake ran");
}

#[cfg(unix)]
fn alive(pid: u32) -> bool {
    let zombie = std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| {
        s.rsplit(')')
            .next()
            .is_some_and(|r| r.trim_start().starts_with('Z'))
    });
    // SAFETY: signal 0 only checks that the process exists.
    let exists = unsafe { libc::kill(pid as libc::pid_t, 0) } == 0;
    exists && !zombie
}

#[cfg(windows)]
fn alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    // SAFETY: plain Win32 calls on a handle opened and closed here.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let mut code = 0u32;
        let ok = GetExitCodeProcess(h, &mut code) != 0;
        CloseHandle(h);
        ok && code == STILL_ACTIVE as u32
    }
}
