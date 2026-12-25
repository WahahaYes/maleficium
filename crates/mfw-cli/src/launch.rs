//! A launch of the app: it shows the window that is open on its data dir, or
//! becomes the host. And the app started with no window, on its own.

use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::time::Duration;

use mfw_project::Dirs;
use mfw_project::endpoint::{self, Bound, Endpoint};
use mfw_project::engine::EngineCfg;
use mfw_project::proc::{self, CancelToken, ChildSpec, Ended, Stream};
use tokio::io::AsyncWriteExt;

use crate::host::{HELLO, Hello, Host, LONGEST_LINE, OK, SHOW, Show, is_token};

/// How long a launch, or an agent, waits for an app that holds the endpoint to
/// answer.
pub(crate) const PATIENCE: Duration = Duration::from_secs(10);
/// How long it waits between two tries.
const RETRY: Duration = Duration::from_millis(50);
/// How long the system's own launcher may take to start the app.
const LAUNCHER: Duration = Duration::from_secs(10);

/// How a launch goes on.
pub enum HandOff {
    /// The open app showed its window.
    Shown,
    /// No app is open, and this process is the host now.
    BecomeHost(Host),
}

/// Has the app that is open on `dirs` show its window, or becomes the host
/// when there is none. An app that holds the endpoint without answering may be
/// starting or closing, so both are tried again for as long as `patience`.
///
/// Writes nothing to the data dir.
pub fn hand_off(dirs: &Dirs, patience: Duration) -> io::Result<HandOff> {
    let endpoint = endpoint::path(dirs)?;
    let runtime = crate::runtime()?;
    let tries = async {
        loop {
            if show(&endpoint).await.is_ok() {
                return Ok(None);
            }
            let bound = endpoint::bind(&endpoint).await.map_err(|e| {
                io::Error::new(e.kind(), format!("cannot listen on {endpoint}: {e}"))
            })?;
            if let Bound::Host(listener) = bound {
                return Ok(Some(listener));
            }
            tokio::time::sleep(RETRY).await;
        }
    };
    let found = runtime.block_on(async { tokio::time::timeout(patience, tries).await });
    let found: io::Result<_> = found.unwrap_or_else(|_| {
        let why = "Maleficium is already open on this data folder and does not answer";
        Err(io::Error::new(io::ErrorKind::TimedOut, why))
    });
    Ok(match found? {
        Some(listener) => HandOff::BecomeHost(Host::new(runtime, listener)),
        None => HandOff::Shown,
    })
}

/// Starts the app on `dirs` with no window, so that it outlives this process
/// and the program this process serves. An error says why the system does not
/// allow that. The app is started, not yet reachable, when this returns.
///
/// `exe` is absolute: the app's executable, or its AppImage. The app gets no
/// option but these, so `engine` has what the environment names too.
pub fn background(exe: &Path, dirs: &Dirs, engine: &EngineCfg) -> Result<(), String> {
    let app = app(exe, dirs, engine);
    // systemd ends a service or a scope with all that is in its cgroup, which
    // a new session does not leave.
    if cfg!(target_os = "linux") && Path::new("/run/systemd/system").exists() {
        return ask_system(&own_unit(&app, |name| std::env::var_os(name)));
    }
    if cfg!(target_os = "macos")
        && let Some(bundle) = bundle(exe)
    {
        return ask_system(&opened(&app, bundle));
    }
    proc::spawn_detached(&app)
}

/// The app itself. Its folder is the one it runs in: the launcher's may be a
/// project, which Windows would not let anyone delete.
fn app(exe: &Path, dirs: &Dirs, engine: &EngineCfg) -> ChildSpec {
    let mut app = ChildSpec::new(exe, exe.parent().unwrap_or(exe));
    app.args = vec!["--data-dir".into(), dirs.data().into()];
    for (option, path) in [("--engine", &engine.exe), ("--dumps", &engine.dumps)] {
        if let Some(path) = path {
            app.args.extend([option.into(), path.into()]);
        }
    }
    app.args.push("--background".into());
    // No option names it, and `--data-dir` alone would move it.
    app.env = vec![("MFW_CACHE_DIR".into(), dirs.cache().into())];
    app
}

/// What the app finds the desktop with, and how an AppImage starts where it
/// cannot be mounted.
const PASSED_ON: [&str; 6] = [
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XAUTHORITY",
    "XDG_RUNTIME_DIR",
    "GDK_BACKEND",
    "APPIMAGE_EXTRACT_AND_RUN",
];

/// `app` in a systemd unit of its own. It has the user manager's environment,
/// but for [`PASSED_ON`], which it has or lacks as this process does.
fn own_unit(app: &ChildSpec, var: impl Fn(&str) -> Option<OsString>) -> ChildSpec {
    let mut run = ChildSpec::new("systemd-run", &app.cwd);
    run.args = [
        "--user",
        "--quiet",
        "--collect",
        "--description=Maleficium",
        // It fails when the app cannot be run.
        "--service-type=exec",
        // A browser that the app opened stays when the app ends.
        "--property=KillMode=process",
        // An engine that ran out of memory does not end the app.
        "--property=OOMPolicy=continue",
    ]
    .map(OsString::from)
    .to_vec();
    let passed = PASSED_ON.map(|name| (name.into(), var(name)));
    let own = app
        .env
        .iter()
        .map(|(name, value)| (name.clone(), Some(value.clone())));
    for (name, value) in passed.into_iter().chain(own) {
        run.args.push(match value {
            Some(value) => join(["--setenv=".into(), name, "=".into(), value]),
            None => join(["--property=UnsetEnvironment=".into(), name]),
        });
    }
    run.args.extend(["--".into(), app.program.clone().into()]);
    // systemd reads `$NAME` in an argument as a variable, and `$$` as `$`.
    run.args
        .extend(app.args.iter().map(|arg| match arg.to_str() {
            Some(arg) => arg.replace('$', "$$").into(),
            None => arg.clone(),
        }));
    run
}

/// The macOS bundle that `exe` is the program of.
fn bundle(exe: &Path) -> Option<&Path> {
    let bundle = exe.ancestors().nth(3)?;
    bundle
        .extension()
        .is_some_and(|e| e == "app")
        .then_some(bundle)
}

/// `app`, whose bundle is `bundle`, started by macOS: a new instance, behind
/// the other windows.
fn opened(app: &ChildSpec, bundle: &Path) -> ChildSpec {
    let mut open = ChildSpec::new("/usr/bin/open", &app.cwd);
    open.args = ["-n", "-g", "-a"].map(OsString::from).to_vec();
    open.args.push(bundle.into());
    for (name, value) in &app.env {
        let set = join([name.clone(), "=".into(), value.clone()]);
        open.args.extend(["--env".into(), set]);
    }
    open.args.push("--args".into());
    open.args.extend_from_slice(&app.args);
    open
}

fn join<const N: usize>(parts: [OsString; N]) -> OsString {
    parts.into_iter().collect()
}

/// Runs the system's launcher, which ends once the app is started.
fn ask_system(launcher: &ChildSpec) -> Result<(), String> {
    let mut said = String::new();
    let ended = proc::run(
        launcher,
        LAUNCHER,
        &CancelToken::new(),
        &mut |from, line| {
            if from == Stream::Stderr {
                said = format!("{said}: {line}");
            }
        },
    );
    let why = match ended {
        Ended::Exited(status) if status.success() => return Ok(()),
        Ended::Exited(status) => status.to_string(),
        Ended::SpawnFailed(why) => why,
        ended => format!("{ended:?}"),
    };
    let launcher = launcher.program.display();
    Err(format!("{launcher} did not start the app: {why}{said}"))
}

/// Whether this process is on a desktop that the app could open a window on.
#[cfg(not(any(windows, target_os = "macos")))]
pub fn display() -> bool {
    finds_display(|name| std::env::var_os(name))
}

/// Whether GTK finds a display. It tries `wayland-0` when no Wayland display is
/// named, and X11 last.
#[cfg(not(any(windows, target_os = "macos")))]
fn finds_display(var: impl Fn(&str) -> Option<OsString>) -> bool {
    let wayland = match var("WAYLAND_DISPLAY") {
        Some(name) => !name.is_empty(),
        None => {
            var("XDG_RUNTIME_DIR").is_some_and(|dir| Path::new(&dir).join("wayland-0").exists())
        }
    };
    wayland || var("DISPLAY").is_some_and(|name| !name.is_empty())
}

/// Whether this process is on a desktop that the app could open a window on:
/// not one of an SSH session, whoever is logged in at the screen.
#[cfg(target_os = "macos")]
pub fn display() -> bool {
    #[link(name = "Security", kind = "framework")]
    unsafe extern "C" {
        fn SessionGetInfo(session: u32, id: *mut u32, attributes: *mut u32) -> i32;
    }
    const CALLER_SECURITY_SESSION: u32 = u32::MAX;
    const SESSION_HAS_GRAPHIC_ACCESS: u32 = 0x10;
    let (mut id, mut attributes) = (0, 0);
    // SAFETY: writes the two numbers and keeps neither pointer.
    let failed = unsafe { SessionGetInfo(CALLER_SECURITY_SESSION, &mut id, &mut attributes) };
    failed == 0 && attributes & SESSION_HAS_GRAPHIC_ACCESS != 0
}

/// Whether this process is on a desktop that the app could open a window on:
/// not one of a service or an SSH session.
#[cfg(windows)]
pub fn display() -> bool {
    use windows_sys::Win32::System::StationsAndDesktops::{
        GetProcessWindowStation, GetUserObjectInformationW, UOI_FLAGS, USEROBJECTFLAGS,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::WSF_VISIBLE;
    let mut flags = USEROBJECTFLAGS::default();
    // SAFETY: the station's handle is not ours to close, and `flags` is passed
    // with its size.
    let known = unsafe {
        GetUserObjectInformationW(
            GetProcessWindowStation(),
            UOI_FLAGS,
            (&raw mut flags).cast(),
            size_of::<USEROBJECTFLAGS>() as u32,
            std::ptr::null_mut(),
        )
    };
    known != 0 && flags.dwFlags & WSF_VISIBLE as u32 != 0
}

/// Who the host is.
pub(crate) async fn hello(endpoint: &Endpoint) -> io::Result<Hello> {
    Ok(serde_json::from_str(&ask(endpoint, HELLO).await?)?)
}

/// Has the host show its window.
async fn show(endpoint: &Endpoint) -> io::Result<()> {
    allow_focus(&hello(endpoint).await?);
    let show = Show {
        token: token(|name| std::env::var(name).ok()),
    };
    let line = format!("{SHOW} {}", serde_json::to_string(&show)?);
    match ask(endpoint, &line).await?.as_str() {
        OK => Ok(()),
        _ => Err(io::ErrorKind::InvalidData.into()),
    }
}

/// What the desktop gave this launch to take the focus with: on Wayland an
/// activation token, on X11 a startup id.
fn token(var: impl Fn(&str) -> Option<String>) -> Option<String> {
    let given = ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"];
    let mut given = given.iter().filter_map(|name| var(name));
    given.find(|token| is_token(token))
}

/// Lets the host take the focus. Windows gives that right to the program in
/// front and to one it started, as this launch is. The window's taskbar button
/// flashes when it is refused.
#[cfg(windows)]
fn allow_focus(host: &Hello) {
    use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
    // SAFETY: takes a number and no pointer.
    unsafe { AllowSetForegroundWindow(host.pid) };
}

#[cfg(not(windows))]
fn allow_focus(_: &Hello) {}

/// The host's reply to a control line, on a connection of its own.
async fn ask(endpoint: &Endpoint, line: &str) -> io::Result<String> {
    let mut stream = endpoint::connect(endpoint).await?;
    stream.write_all(format!("{line}\n").as_bytes()).await?;
    stream.flush().await?;
    Ok(endpoint::read_first_line(stream, LONGEST_LINE).await?.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_gets_its_dirs_and_its_engine_and_runs_in_its_own_folder() {
        let at = mfw_project::test_scratch::dir("app");
        let dirs = Dirs::new(&at.join("data"), &at.join("cache"));
        let mut engine = EngineCfg::default();
        let expected: [OsString; 3] = [
            "--data-dir".into(),
            dirs.data().into(),
            "--background".into(),
        ];
        assert_eq!(app(&at.join("exe"), &dirs, &engine).args, expected);

        engine.exe = Some(at.join("engine"));
        engine.dumps = Some(at.join("dumps"));
        let app = app(&at.join("exe"), &dirs, &engine);
        assert_eq!(app.program, at.join("exe"));
        assert_eq!(app.cwd, at);
        assert_eq!(app.env, [("MFW_CACHE_DIR".into(), dirs.cache().into())]);
        let expected: [OsString; 7] = [
            "--data-dir".into(),
            dirs.data().into(),
            "--engine".into(),
            at.join("engine").into(),
            "--dumps".into(),
            at.join("dumps").into(),
            "--background".into(),
        ];
        assert_eq!(app.args, expected);
    }

    /// The app of `exe` on `/d`, with an engine and no dumps.
    #[cfg(unix)]
    fn app_of(exe: &str) -> ChildSpec {
        let dirs = Dirs::new(Path::new("/d"), Path::new("/c"));
        let engine = EngineCfg {
            exe: Some("/$HOME/engine".into()),
            ..EngineCfg::default()
        };
        app(Path::new(exe), &dirs, &engine)
    }

    #[cfg(unix)]
    #[test]
    fn systemd_runs_the_app_on_this_display_in_a_unit_that_ends_only_the_app() {
        let run = own_unit(&app_of("/opt/$x/maleficium"), |name| match name {
            "DISPLAY" => Some(":7".into()),
            "GDK_BACKEND" => Some("".into()),
            _ => None,
        });
        assert_eq!(run.program, Path::new("systemd-run"));
        let expected = [
            "--user",
            "--quiet",
            "--collect",
            "--description=Maleficium",
            "--service-type=exec",
            "--property=KillMode=process",
            "--property=OOMPolicy=continue",
            "--setenv=DISPLAY=:7",
            "--property=UnsetEnvironment=WAYLAND_DISPLAY",
            "--property=UnsetEnvironment=XAUTHORITY",
            "--property=UnsetEnvironment=XDG_RUNTIME_DIR",
            "--setenv=GDK_BACKEND=",
            "--property=UnsetEnvironment=APPIMAGE_EXTRACT_AND_RUN",
            "--setenv=MFW_CACHE_DIR=/c",
            "--",
            "/opt/$x/maleficium",
            "--data-dir",
            "/d",
            "--engine",
            "/$$HOME/engine",
            "--background",
        ];
        assert_eq!(run.args, expected);
    }

    #[cfg(unix)]
    #[test]
    fn macos_opens_the_bundle_an_executable_is_in() {
        let exe = "/Applications/Maleficium.app/Contents/MacOS/maleficium";
        let found = bundle(Path::new(exe)).expect("a bundle");
        let open = opened(&app_of(exe), found);
        assert_eq!(open.program, Path::new("/usr/bin/open"));
        let expected = [
            "-n",
            "-g",
            "-a",
            "/Applications/Maleficium.app",
            "--env",
            "MFW_CACHE_DIR=/c",
            "--args",
            "--data-dir",
            "/d",
            "--engine",
            "/$HOME/engine",
            "--background",
        ];
        assert_eq!(open.args, expected);
        assert_eq!(bundle(Path::new("/src/target/debug/maleficium")), None);
    }

    #[test]
    fn a_launcher_that_fails_says_why() {
        let nowhere = mfw_project::test_scratch::dir("launcher");
        std::fs::create_dir_all(&nowhere).expect("a folder");
        let launcher = ChildSpec::new(nowhere.join("no-launcher"), &nowhere);
        let why = ask_system(&launcher).expect_err("no such launcher");
        assert!(why.contains("no-launcher did not start the app: "), "{why}");
        #[cfg(unix)]
        {
            let mut launcher = ChildSpec::new("sh", &nowhere);
            launcher.args = ["-c", "echo no bus >&2; exit 1"].map(OsString::from).into();
            let why = ask_system(&launcher).expect_err("it fails");
            assert_eq!(why, "sh did not start the app: exit status: 1: no bus");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_display_is_one_that_gtk_finds() {
        let with = mfw_project::test_scratch::dir("display");
        let without = with.join("empty");
        std::fs::create_dir_all(&without).expect("a folder");
        std::fs::write(with.join("wayland-0"), "").expect("a socket's stand-in");
        let (with, without) = (with.to_str(), without.to_str());
        for (wayland, runtime, x11, found) in [
            (Some("wayland-1"), without, None, true),
            (None, with, None, true),
            (None, without, Some(":0"), true),
            (Some(""), with, Some(":0"), true),
            (Some(""), with, None, false),
            (None, without, Some(""), false),
            (None, None, None, false),
        ] {
            let var = |name: &str| match name {
                "WAYLAND_DISPLAY" => wayland.map(OsString::from),
                "XDG_RUNTIME_DIR" => runtime.map(OsString::from),
                "DISPLAY" => x11.map(OsString::from),
                _ => None,
            };
            assert_eq!(finds_display(var), found, "{wayland:?} {runtime:?} {x11:?}");
        }
    }

    #[test]
    fn a_launch_passes_on_the_token_it_was_given() {
        for (activation, startup, passed) in [
            (Some("wayland"), Some("x11"), Some("wayland")),
            (Some(""), Some("x11"), Some("x11")),
            (None, Some("x11"), Some("x11")),
            (None, None, None),
        ] {
            let var = |name: &str| match name {
                "XDG_ACTIVATION_TOKEN" => activation.map(str::to_owned),
                "DESKTOP_STARTUP_ID" => startup.map(str::to_owned),
                _ => None,
            };
            assert_eq!(token(var).as_deref(), passed);
        }
    }
}
