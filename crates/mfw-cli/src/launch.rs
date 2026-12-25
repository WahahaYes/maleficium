//! A launch of the app: the app that is open on its data dir shows its window,
//! or this process becomes the host. And the app started with no window, on its own.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use mfw_project::Dirs;
use mfw_project::dirs::env_path;
use mfw_project::endpoint::{self, Bound, Endpoint};
use mfw_project::engine::EngineCfg;
use mfw_project::guard::resolved;
use mfw_project::proc::{self, CancelToken, ChildSpec, Ended, Stream};
use tokio::io::AsyncWriteExt;

use crate::host::{HELLO, Hello, Host, LONGEST_LINE, NO, OK, SHOW, Show, is_token};

/// How long a launch, or an agent, waits for an app that holds the endpoint to
/// answer.
pub(crate) const PATIENCE: Duration = Duration::from_secs(10);
/// How long it waits between two tries.
pub(crate) const RETRY: Duration = Duration::from_millis(50);
/// How long the system's own launcher may take to start the app.
const LAUNCHER: Duration = Duration::from_secs(10);

/// How a launch goes on.
pub enum HandOff {
    /// The app is open, and shows its window if this launch is for one.
    Open,
    /// No app is open, and this process is the host now.
    BecomeHost(Host),
}

/// Finds the app that is open on `dirs`, which shows its window for a launch
/// with a `window`, or becomes the host when there is none. An app that holds
/// the endpoint without answering may be starting or ending, so both are tried
/// again for as long as `patience`.
///
/// Writes nothing to the data dir.
pub fn hand_off(dirs: &Dirs, window: bool, patience: Duration) -> io::Result<HandOff> {
    let endpoint = endpoint::path(dirs)?;
    let runtime = crate::runtime()?;
    let tries = async {
        loop {
            let answer = match window {
                true => show(&endpoint).await,
                false => hello(&endpoint).await.map(|_| Ok(())),
            };
            if let Ok(shown) = answer {
                return shown.map(|()| None).map_err(io::Error::other);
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
        None => HandOff::Open,
    })
}

/// What starts the app this process is of: its AppImage, or its executable.
/// Asked before an update can replace that, when Linux no longer names it.
pub(crate) fn own_exe() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| format!("cannot find the app: {e}"))?;
    let exe = resolved(&exe);
    Ok(app_image(&exe, env_path).unwrap_or(exe))
}

/// The AppImage that `exe` is in. An agent that is an AppImage itself passes on
/// variables that name its own.
fn app_image(exe: &Path, var: impl Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    let unpacked = resolved(&var("APPDIR")?);
    var("APPIMAGE").filter(|_| exe.starts_with(unpacked))
}

/// Starts the app on `dirs` with no window, so that it outlives this process
/// and the program this process serves. An error says why it cannot: there is
/// no display, or the system does not allow it. After an error about time, the
/// app may still come. The app is started, not yet reachable, when this
/// returns.
///
/// `exe` is absolute: the app's executable, or its AppImage. `named` is the
/// engine an option or the environment names. One found beside this executable
/// is not passed: in an AppImage it is gone once this process ends, and the app
/// finds its own.
pub(crate) fn background(exe: &Path, dirs: &Dirs, named: &EngineCfg) -> Result<(), String> {
    if !display() {
        return Err("there is no display to open the app on".to_owned());
    }
    let app = app(exe, dirs, named);
    // systemd ends a service or a scope with all that is in its cgroup, which
    // a new session does not leave.
    if cfg!(target_os = "linux") && Path::new("/run/systemd/system").exists() {
        return ask_system(&own_unit(&app, var));
    }
    if cfg!(target_os = "macos")
        && let Some(bundle) = bundle(exe)
    {
        return ask_system(&opened(&app, bundle));
    }
    proc::spawn_detached(&app)
}

/// The app itself. It does not run in the launcher's folder, which may be a
/// project that Windows would then not let anyone delete.
fn app(exe: &Path, dirs: &Dirs, named: &EngineCfg) -> ChildSpec {
    let mut app = ChildSpec::new(exe, exe.parent().unwrap_or(exe));
    app.args = vec!["--data-dir".into(), dirs.data().into()];
    for (option, path) in [("--engine", &named.exe), ("--dumps", &named.dumps)] {
        if let Some(path) = path {
            app.args.extend([option.into(), path.into()]);
        }
    }
    app.args.push("--background".into());
    // No option names it, and `--data-dir` alone would move it.
    app.env = vec![("MFW_CACHE_DIR".into(), dirs.cache().into())];
    app
}

/// This process's variable `name`. A client may pass few of its own on, so the
/// runtime folder is then the one the system made.
fn var(name: &str) -> Option<OsString> {
    let of_system = || (name == RUNTIME_DIR).then(runtime_dir).flatten();
    let own = std::env::var_os(name).filter(|value| name != RUNTIME_DIR || !value.is_empty());
    own.or_else(of_system)
}

const RUNTIME_DIR: &str = "XDG_RUNTIME_DIR";

/// The folder systemd makes for a user who is logged in.
fn runtime_dir() -> Option<OsString> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let user = std::fs::metadata("/proc/self").ok()?.uid();
        let dir = format!("/run/user/{user}");
        let is_own = std::fs::metadata(&dir).is_ok_and(|m| m.is_dir() && m.uid() == user);
        is_own.then(|| dir.into())
    }
    #[cfg(not(unix))]
    None
}

const WAYLAND: &str = "WAYLAND_DISPLAY";
const DISPLAYS: [&str; 2] = [WAYLAND, "DISPLAY"];

/// Whether this process is given a display. `None` when nothing says so, and
/// the user manager knows; an empty variable says there is none.
fn own_display(var: impl Fn(&str) -> Option<OsString>) -> Option<bool> {
    let named = DISPLAYS.map(var);
    let is_told = named.iter().any(Option::is_some);
    is_told.then(|| named.iter().flatten().any(|name| !name.is_empty()))
}

/// What GTK opens a display with.
const DESKTOP: [&str; 4] = ["DISPLAY", WAYLAND, "XAUTHORITY", "GDK_BACKEND"];

/// What the app finds the desktop with, and how an AppImage starts where it
/// cannot be mounted.
const PASSED_ON: [&str; 6] = [
    "DISPLAY",
    WAYLAND,
    "XAUTHORITY",
    RUNTIME_DIR,
    "GDK_BACKEND",
    "APPIMAGE_EXTRACT_AND_RUN",
];

/// A program that reaches the user manager, which it finds in the runtime folder.
fn manager_tool(program: &str, cwd: &Path, var: impl Fn(&str) -> Option<OsString>) -> ChildSpec {
    let mut tool = ChildSpec::new(program, cwd);
    let runtime_dir = var(RUNTIME_DIR).map(|dir| (RUNTIME_DIR.into(), dir));
    tool.env.extend(runtime_dir);
    tool
}

/// `app` in a systemd unit of its own. It has the user manager's environment,
/// but for [`PASSED_ON`], which it has or lacks as this process does. When the
/// manager is the one that knows the display, its own [`DESKTOP`] stays.
fn own_unit(app: &ChildSpec, var: impl Fn(&str) -> Option<OsString>) -> ChildSpec {
    let mut run = manager_tool("systemd-run", &app.cwd, &var);
    run.args = [
        "--user",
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
    run.args.push(join([
        "--working-directory=".into(),
        app.cwd.clone().into(),
    ]));
    let asks_manager = own_display(&var).is_none();
    let set = |name: OsString, value: OsString| join(["--setenv=".into(), name, "=".into(), value]);
    for name in PASSED_ON {
        if asks_manager && DESKTOP.contains(&name) {
            continue;
        }
        run.args.push(match var(name) {
            Some(value) => set(name.into(), value),
            // Unset, GTK takes it for `wayland-0`, before any X11 display.
            None if name == WAYLAND => set(name.into(), "".into()),
            None => join(["--property=UnsetEnvironment=".into(), name.into()]),
        });
    }
    let own = app.env.iter().cloned();
    run.args.extend(own.map(|(name, value)| set(name, value)));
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

/// Whether a display is named that the app could open a window on: this
/// process's, or the one of the desktop the user is logged in to.
#[cfg(not(any(windows, target_os = "macos")))]
fn display() -> bool {
    own_display(var).unwrap_or_else(manager_display)
}

/// Whether the user manager knows a display. The desktop tells it at login.
#[cfg(not(any(windows, target_os = "macos")))]
fn manager_display() -> bool {
    let mut ask = manager_tool("systemctl", Path::new("/"), var);
    ask.args = ["--user", "show-environment"].map(OsString::from).to_vec();
    let mut found = false;
    let ended = proc::run(&ask, LAUNCHER, &CancelToken::new(), &mut |from, line| {
        let is_display =
            |(name, value): (&str, &str)| DISPLAYS.contains(&name) && !value.is_empty();
        found |= from == Stream::Stdout && line.split_once('=').is_some_and(is_display);
    });
    found && matches!(ended, Ended::Exited(status) if status.success())
}

/// Whether this process is on a desktop that the app could open a window on:
/// not one of an SSH session, whoever is logged in at the screen.
#[cfg(target_os = "macos")]
fn display() -> bool {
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
fn display() -> bool {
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
async fn hello(endpoint: &Endpoint) -> io::Result<Hello> {
    Ok(serde_json::from_str(&ask(endpoint, HELLO).await?)?)
}

/// Has the host show its window, or say why it cannot open one.
async fn show(endpoint: &Endpoint) -> io::Result<Result<(), String>> {
    allow_focus(&hello(endpoint).await?);
    let show = Show {
        token: token(|name| std::env::var(name).ok()),
    };
    let line = format!("{SHOW} {}", serde_json::to_string(&show)?);
    let answer = ask(endpoint, &line).await?;
    if answer == OK {
        return Ok(Ok(()));
    }
    let why = answer.strip_prefix(NO).and_then(|no| no.strip_prefix(' '));
    let why = why.ok_or(io::ErrorKind::InvalidData)?;
    Ok(Err(why.to_owned()))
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
            "--collect",
            "--description=Maleficium",
            "--service-type=exec",
            "--property=KillMode=process",
            "--property=OOMPolicy=continue",
            "--working-directory=/opt/$x",
            "--setenv=DISPLAY=:7",
            "--setenv=WAYLAND_DISPLAY=",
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
    fn an_app_whose_launcher_was_told_no_display_keeps_the_user_managers() {
        let run = own_unit(&app_of("/opt/maleficium"), |name| match name {
            RUNTIME_DIR => Some("/run/user/7".into()),
            "GDK_BACKEND" => Some("x11".into()),
            _ => None,
        });
        assert_eq!(run.env, [(RUNTIME_DIR.into(), "/run/user/7".into())]);
        let of_environment: Vec<_> = run
            .args
            .iter()
            .filter_map(|arg| arg.to_str())
            .filter(|arg| arg.starts_with("--setenv=") || arg.contains("UnsetEnvironment"))
            .collect();
        assert_eq!(
            of_environment,
            [
                "--setenv=XDG_RUNTIME_DIR=/run/user/7",
                "--property=UnsetEnvironment=APPIMAGE_EXTRACT_AND_RUN",
                "--setenv=MFW_CACHE_DIR=/c",
            ]
        );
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
    fn the_app_image_is_the_one_the_executable_is_in() {
        let at = mfw_project::test_scratch::dir("app-image");
        let var = |name: &str| match name {
            "APPDIR" => Some(at.join("mount")),
            "APPIMAGE" => Some(at.join("App.AppImage")),
            _ => None,
        };
        let inside = at.join("mount/usr/bin/maleficium");
        assert_eq!(app_image(&inside, var), Some(at.join("App.AppImage")));
        assert_eq!(app_image(&at.join("bin/maleficium"), var), None);
        assert_eq!(app_image(&inside, |_| None), None);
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

    #[test]
    fn an_empty_display_is_none_and_an_unset_one_is_not_known() {
        for (wayland, x11, known) in [
            (Some("wayland-1"), None, Some(true)),
            (None, Some(":0"), Some(true)),
            (Some(""), Some(":0"), Some(true)),
            (Some(""), None, Some(false)),
            (None, Some(""), Some(false)),
            (None, None, None),
        ] {
            let var = |name: &str| match name {
                "WAYLAND_DISPLAY" => wayland.map(OsString::from),
                "DISPLAY" => x11.map(OsString::from),
                _ => None,
            };
            assert_eq!(own_display(var), known, "{wayland:?} {x11:?}");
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
