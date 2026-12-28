//! The child runner against the fake engine: deadlines with the pipes held
//! open, tree kill, cancel, and the stale-install precheck. And a program
//! started to outlive the tree it was started from.

use mfw_project::proc::{self, CancelToken, ChildSpec, Ended, Identity, Stream};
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
    });
    (ended, lines)
}

#[test]
fn a_run_streams_both_pipes_and_reports_the_exit() {
    let dir = scratch("stream");
    let spec = spec(
        &dir,
        Path::new(FAKE),
        r#"[{"out": "one"}, {"err": "two"}, {"exit": 3}]"#,
    );
    let (ended, mut lines) = run(&spec, Duration::from_secs(20), &CancelToken::new());
    let Ended::Exited(status) = ended else {
        panic!("{ended:?}");
    };
    assert_eq!(status.code(), Some(3));
    lines.sort_by_key(|(s, _)| *s == Stream::Stderr);
    assert_eq!(
        lines,
        [
            (Stream::Stdout, "one".to_string()),
            (Stream::Stderr, "two".to_string())
        ]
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
    let next = dir.join("next");
    let identity = Identity::record(&[&engine, &next]);
    assert_eq!(identity.changed(), None);
    // One that is away for a moment, or was not there yet, is not replaced.
    let away = dir.join("away");
    std::fs::rename(&engine, &away).unwrap();
    assert_eq!(identity.changed(), None);
    std::fs::rename(&away, &engine).unwrap();
    // An install renames a new file over the old one.
    std::fs::copy(FAKE, &next).unwrap();
    std::fs::OpenOptions::new()
        .write(true)
        .open(&next)
        .unwrap()
        .set_len(std::fs::metadata(FAKE).unwrap().len() + 1)
        .unwrap();
    assert_eq!(identity.changed(), None);
    std::fs::rename(&next, &engine).unwrap();
    let mut spec = spec(&dir, &engine, r#"[{"out": "ran"}]"#);
    spec.precheck = Some(Arc::new(move || identity.changed()));
    let (ended, lines) = run(&spec, Duration::from_secs(20), &CancelToken::new());
    assert_eq!(ended, Ended::Updated(engine));
    assert!(lines.is_empty());
    assert!(!dir.join("log").exists(), "the fake ran");
}

/// Which program of the tests below this process is.
const ROLE: &str = "PROC_TEST_ROLE";
/// What the launcher's one line starts with.
const SAID: &str = "launcher: ";
/// The paths that the launcher and the app are given.
const PATHS: &str = "PROC_TEST_PATHS";

/// This test program again, playing `role` in `dir`.
fn role(dir: &Path, role: &str) -> ChildSpec {
    let mut spec = ChildSpec::new(std::env::current_exe().unwrap(), dir);
    spec.args = ["--exact", "roles", "--include-ignored", "--nocapture"]
        .map(Into::into)
        .to_vec();
    spec.env = vec![(ROLE.into(), role.into())];
    spec
}

/// Not a test: the launcher starts the app and says how that went, and both
/// then stay.
#[test]
#[ignore = "the programs that the tests of spawn_detached run"]
fn roles() {
    let dir = std::env::current_dir().unwrap();
    match std::env::var(ROLE).as_deref() {
        Ok("launcher") => {
            // The test puts it in a job first.
            while !dir.join("go").exists() {
                std::thread::sleep(Duration::from_millis(20));
            }
            let started = proc::spawn_detached(&role(&dir, "app"));
            while started.is_ok() && !dir.join("app").exists() {
                std::thread::sleep(Duration::from_millis(20));
            }
            println!("\n{SAID}{started:?}");
        }
        Ok("app") => {
            std::fs::write(dir.join("paths"), std::env::var(PATHS).unwrap_or_default()).unwrap();
            std::fs::write(dir.join("pid"), std::process::id().to_string()).unwrap();
            std::fs::rename(dir.join("pid"), dir.join("app")).unwrap();
        }
        _ => return,
    }
    std::thread::sleep(Duration::from_secs(60));
}

/// The pid of the app that the launcher in `dir` started.
fn app_pid(dir: &Path) -> u32 {
    let pid = std::fs::read_to_string(dir.join("app")).expect("the app started");
    pid.parse().unwrap()
}

/// What a launcher in `dir` said, whose whole tree [`proc::run`] then killed.
fn launch_and_kill(dir: &Path) -> String {
    std::fs::write(dir.join("go"), "").unwrap();
    let cancel = CancelToken::new();
    let mut said = None;
    let mut launcher = role(dir, "launcher");
    // It is in an AppImage.
    launcher.env.extend(
        [
            ("APPIMAGE", "/opt/x.AppImage"),
            ("APPDIR", "/tmp/.mount_x"),
            (PATHS, "/tmp/.mount_x/usr/lib:/opt/lib"),
        ]
        .map(|(name, value)| (name.into(), value.into())),
    );
    let ended = proc::run(
        &launcher,
        Duration::from_secs(20),
        &cancel,
        &mut |_, line| {
            if let Some(line) = line.strip_prefix(SAID) {
                said = Some(line.to_string());
                cancel.cancel();
            }
        },
    );
    assert_eq!(ended, Ended::Cancelled);
    said.unwrap()
}

#[cfg(unix)]
#[test]
fn a_detached_program_outlives_the_tree_that_started_it() {
    let dir = scratch("detached");
    assert_eq!(launch_and_kill(&dir), "Ok(())");
    let pid = app_pid(&dir) as libc::pid_t;
    std::thread::sleep(Duration::from_millis(200));
    let lives = alive(pid as u32);
    // SAFETY: a plain syscall.
    let session = unsafe { libc::getsid(pid) };
    // SAFETY: a plain syscall, on the app this test started.
    unsafe { libc::kill(pid, libc::SIGKILL) };
    assert!(lives);
    assert_eq!(session, pid, "it leads a session of its own");
    let paths = std::fs::read_to_string(dir.join("paths")).unwrap();
    assert_eq!(paths, "/opt/lib", "it got the libraries of the image");

    let missing = ChildSpec::new(dir.join("missing"), &dir);
    let why = proc::spawn_detached(&missing).unwrap_err();
    assert!(why.contains("missing on its own: "), "{why}");
}

#[cfg(windows)]
mod jobs {
    use super::*;
    use std::io::Read;
    use std::os::windows::io::AsRawHandle;
    use std::process::{Command, Stdio};
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, OpenProcess, PROCESS_TERMINATE, TerminateProcess,
    };

    /// A job that ends its processes when it closes, and lets one out or not.
    fn job(lets_out: bool) -> HANDLE {
        let mut limits = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if lets_out {
            limits |= JOB_OBJECT_LIMIT_BREAKAWAY_OK;
        }
        // SAFETY: a new handle, and a struct passed with its size.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            assert!(!job.is_null());
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = limits;
            let set = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            assert_ne!(set, 0);
            job
        }
    }

    /// What a launcher said that was in `jobs`, each in the one before it, once
    /// the first was terminated. Its output has then ended.
    fn launch_in(dir: &Path, jobs: &[HANDLE]) -> String {
        let spec = role(dir, "launcher");
        let mut launcher = Command::new(&spec.program)
            .args(&spec.args)
            .envs(spec.env)
            .current_dir(dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        for job in jobs {
            // SAFETY: both handles are live.
            assert_ne!(
                unsafe { AssignProcessToJobObject(*job, launcher.as_raw_handle()) },
                0
            );
        }
        std::fs::write(dir.join("go"), "").unwrap();
        let mut out = launcher.stdout.take().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (mut said, mut buf) = (Vec::new(), [0; 1024]);
            while let Ok(n @ 1..) = out.read(&mut buf) {
                said.extend(&buf[..n]);
                let _ = tx.send(String::from_utf8_lossy(&said).into_owned());
            }
        });
        let mut said = String::new();
        while !said
            .split_once(SAID)
            .is_some_and(|(_, line)| line.contains('\n'))
        {
            said = rx
                .recv_timeout(Duration::from_secs(20))
                .expect("the launcher speaks");
        }
        // SAFETY: the handle is live.
        unsafe { TerminateJobObject(jobs[0], 1) };
        launcher.wait().unwrap();
        let ended = rx.recv_timeout(GRACE);
        assert_eq!(
            ended,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected),
            "its pipe is open"
        );
        for job in jobs {
            // SAFETY: closed once.
            unsafe { CloseHandle(*job) };
        }
        let (_, line) = said.split_once(SAID).unwrap();
        line.lines().next().unwrap().to_string()
    }

    #[test]
    fn a_job_that_keeps_a_detached_program_is_an_error() {
        let dir = scratch("kept");
        let said = launch_and_kill(&dir);
        assert!(said.contains("its job keeps it"), "{said}");
        assert!(!dir.join("app").exists());

        // The inner job lets it out, into the outer one.
        let dir = scratch("kept-by-the-outer");
        let said = launch_in(&dir, &[job(false), job(true)]);
        assert!(said.contains("its job keeps it"), "{said}");
    }

    #[test]
    #[ignore = "run the test program itself: cargo keeps what it runs in a job"]
    fn a_detached_program_outlives_the_job_that_started_it() {
        let mut held = 0;
        // SAFETY: asks about this process, and writes the answer to `held`.
        unsafe { IsProcessInJob(GetCurrentProcess(), std::ptr::null_mut(), &mut held) };
        assert_eq!(held, 0, "this test is in a job already");

        let dir = scratch("let-out");
        assert_eq!(launch_in(&dir, &[job(true)]), "Ok(())");
        let pid = app_pid(&dir);
        let lives = alive(pid);
        // SAFETY: a handle opened and closed here, to the app this test started.
        unsafe {
            let app = OpenProcess(PROCESS_TERMINATE, 0, pid);
            TerminateProcess(app, 0);
            CloseHandle(app);
        }
        assert!(lives);
    }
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
