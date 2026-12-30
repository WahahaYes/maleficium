//! A launch of the app: the app that is open on its data dir shows its window,
//! or this process becomes the host. And the app started with no window, on its own.

use std::ffi::OsString;
use std::fs::File;
use std::io;
use std::path::Path;
use std::process::ChildStderr;
use std::time::Duration;

use mfw_project::Dirs;
use mfw_project::endpoint::{self, Listener};
use mfw_project::proc::{self, ChildSpec};
use tokio::io::AsyncWriteExt;

use crate::host::{HELLO, Hello, Host, NO, OK, SHOW, Show, is_token};

/// How long a launch, or an agent, waits for an app that has the data folder to
/// answer.
pub(crate) const PATIENCE: Duration = Duration::from_secs(10);
/// How long it waits between two tries.
pub(crate) const RETRY: Duration = Duration::from_millis(50);
/// How long an app that answers has to show its window. The first one of an
/// install can take over ten seconds on Windows.
const WINDOW: Duration = Duration::from_secs(60);

/// Finds the app that is open on `dirs`, which shows its window for a launch
/// with a `window`, or makes this process the host when there is none. An app
/// that has the data folder without answering may be starting or ending, so both
/// are tried again for as long as [`PATIENCE`]. One that answers is there, and
/// gets [`WINDOW`] to show its window.
pub(crate) fn hand_off(dirs: &Dirs, window: bool) -> io::Result<Option<Host>> {
    let runtime = crate::runtime()?;
    let handed = async {
        loop {
            let found = tokio::time::timeout(PATIENCE, find(dirs)).await;
            let host = match found.unwrap_or_else(|_| {
                let why = "Maleficium is already open on this data folder and does not answer";
                Err(io::Error::new(io::ErrorKind::TimedOut, why))
            })? {
                Found::Free(claim, listener) => return Ok(Some((claim, listener))),
                Found::Open(host) => host,
            };
            if !window {
                return Ok(None);
            }
            let shown = tokio::time::timeout(WINDOW, show(dirs, &host)).await;
            let shown = shown.unwrap_or_else(|_| {
                let why =
                    "Maleficium is already open on this data folder, and its window does not open";
                Ok(Err(why.to_owned()))
            });
            if let Ok(shown) = shown {
                return shown.map(|()| None).map_err(io::Error::other);
            }
            // It ends, or its window is about to close.
            tokio::time::sleep(RETRY).await;
        }
    };
    let handed: io::Result<_> = runtime.block_on(handed);
    Ok(handed?.map(|(claim, listener)| Host::new(runtime, listener, claim)))
}

/// Who has the data folder.
enum Found {
    /// The app that is open.
    Open(Hello),
    /// This process, now.
    Free(File, Listener),
}

/// Asks until an app answers or none has the data folder.
async fn find(dirs: &Dirs) -> io::Result<Found> {
    loop {
        if let Ok(host) = hello(dirs).await {
            return Ok(Found::Open(host));
        }
        if let Some(claim) = endpoint::claim(dirs)? {
            return Ok(Found::Free(claim, Listener::new(dirs)?));
        }
        tokio::time::sleep(RETRY).await;
    }
}

/// Starts the app without a window. What comes back ends when the app does, and
/// says why.
pub(crate) fn background(exe: &Path, args: &[OsString]) -> Result<ChildStderr, String> {
    if is_service() {
        return Err("there is no display to open the app on".to_owned());
    }
    // Not in the launcher's folder, which Windows would then let nobody delete.
    let mut app = ChildSpec::new(exe, exe.parent().unwrap_or(exe));
    app.args = [args, &["--background".into()]].concat();
    proc::spawn_detached(&outside(app))
}

/// Whether this process is in the session of Windows' services, SSH's among
/// them, where nobody sees a window.
fn is_service() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
        let mut session = 0;
        // SAFETY: writes the number and keeps no pointer.
        let known = unsafe { ProcessIdToSessionId(std::process::id(), &mut session) };
        known != 0 && session == 0
    }
    #[cfg(not(windows))]
    false
}

/// `app` as the system starts a program that belongs to no other: macOS opens
/// its bundle. `open` passes on what it says itself, and not what the app says,
/// which is in the app's log.
#[cfg(not(target_os = "linux"))]
fn outside(app: ChildSpec) -> ChildSpec {
    let bundle = app.program.ancestors().nth(3);
    let Some(bundle) = bundle.filter(|b| b.extension().is_some_and(|e| e == "app")) else {
        return app;
    };
    let mut open = ChildSpec::new("/usr/bin/open", &app.cwd);
    open.args = ["-W", "-n", "-g", "-a"].map(OsString::from).to_vec();
    open.args.extend([bundle.into(), "--args".into()]);
    open.args.extend(app.args);
    open
}

/// `app` in a unit of its own, since systemd ends a service or a scope with all
/// that is in its cgroup. It has the display of the user manager, which the
/// desktop told it at login, but for what this process names itself.
#[cfg(target_os = "linux")]
fn outside(app: ChildSpec) -> ChildSpec {
    use std::os::unix::fs::MetadataExt;
    const RUNTIME_DIR: &str = "XDG_RUNTIME_DIR";
    // A client may pass few of its own variables on.
    let of_system = || {
        let user = std::fs::metadata("/proc/self").ok()?.uid();
        Some(std::path::PathBuf::from(format!("/run/user/{user}")))
    };
    let runtime_dir = mfw_project::dirs::env_path(RUNTIME_DIR).or_else(of_system);
    let Some(dir) = runtime_dir.filter(|dir| dir.join("systemd/private").exists()) else {
        return app;
    };
    let mut run = ChildSpec::new("systemd-run", &app.cwd);
    run.env = vec![(RUNTIME_DIR.into(), dir.into())];
    run.args = [
        "--user",
        "--pipe",
        "--quiet",
        "--collect",
        "--description=Maleficium",
        "--expand-environment=no",
        // A browser that the app opened stays when the app ends.
        "--property=KillMode=process",
        // An engine that ran out of memory does not end the app.
        "--property=OOMPolicy=continue",
    ]
    .map(OsString::from)
    .to_vec();
    let own = [
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "XAUTHORITY",
        "GDK_BACKEND",
        "APPIMAGE_EXTRACT_AND_RUN",
    ];
    let own = own.iter().filter(|name| std::env::var_os(name).is_some());
    run.args
        .extend(own.map(|name| format!("--setenv={name}").into()));
    run.args.extend(["--".into(), app.program.into()]);
    run.args.extend(app.args);
    run
}

/// Who the host is.
async fn hello(dirs: &Dirs) -> io::Result<Hello> {
    Ok(serde_json::from_str(&ask(dirs, HELLO).await?)?)
}

/// Has `host` show its window, or say why it cannot open one.
async fn show(dirs: &Dirs, host: &Hello) -> io::Result<Result<(), String>> {
    allow_focus(host);
    let show = Show {
        token: token(|name| std::env::var(name).ok()),
    };
    let line = format!("{SHOW} {}", serde_json::to_string(&show)?);
    let answer = ask(dirs, &line).await?;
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
async fn ask(dirs: &Dirs, line: &str) -> io::Result<String> {
    let mut stream: endpoint::Stream = Box::new(endpoint::connect(dirs).await?);
    stream.write_all(format!("{line}\n").as_bytes()).await?;
    stream.flush().await?;
    Ok(endpoint::read_first_line(stream).await?.0)
}
