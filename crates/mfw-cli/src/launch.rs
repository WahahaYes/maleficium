//! Becoming the app of a data folder, or reaching the one that is open. And
//! starting the app so that it outlives the program that started it.

use std::ffi::OsString;
use std::io::{self, ErrorKind};
use std::path::Path;
use std::process::ChildStderr;
use std::time::Duration;

use mfw_project::Dirs;
use mfw_project::endpoint::{self, Listener};
use mfw_project::proc::{self, ChildSpec};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::time::{sleep, timeout};

use crate::host::{Host, OK, SHOW};

/// How long an open app has to show its window. The first one of an install can
/// take over ten seconds on Windows.
const PATIENCE: Duration = Duration::from_secs(30);
/// How long to wait between two tries.
pub(crate) const RETRY: Duration = Duration::from_millis(50);

/// Makes this process the app on `dirs`. None when another one is, which then
/// shows its window for a launch with a `window`. One that is starting or ending
/// does not answer, so both are tried again.
pub(crate) fn host(dirs: &Dirs, window: bool) -> io::Result<Option<Host>> {
    dirs.make_data().map_err(io::Error::other)?;
    let runtime = crate::runtime()?;
    let found = async {
        loop {
            if let Some(claim) = endpoint::claim(dirs)? {
                return Ok(Some((claim, Listener::new(dirs)?)));
            }
            match ask(dirs, window).await {
                Ok(said) if said == OK => return Ok(None),
                Ok(why) if !why.is_empty() => return Err(io::Error::other(why)),
                Err(e) if e.kind() == ErrorKind::PermissionDenied => return Err(e),
                _ => sleep(RETRY).await,
            }
        }
    };
    let found = runtime.block_on(async { timeout(PATIENCE, found).await });
    let found = found.unwrap_or_else(|_| {
        let why = "Maleficium is already open on this data folder and does not answer";
        Err(io::Error::new(ErrorKind::TimedOut, why))
    })?;
    Ok(found.map(|(claim, listener)| Host {
        runtime,
        listener: Some(listener),
        claim,
    }))
}

/// Asks the open app for its `window`, or only whether it is there. Nothing
/// comes back from one that ends.
async fn ask(dirs: &Dirs, window: bool) -> io::Result<String> {
    let mut app = endpoint::connect(dirs).await?;
    if !window {
        return Ok(OK.to_owned());
    }
    allow_focus();
    // On Wayland an activation token, on X11 a startup id.
    let token = ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"].map(std::env::var);
    let token = token.into_iter().find_map(Result::ok).unwrap_or_default();
    app.write_all(format!("{SHOW}{token}\n").as_bytes()).await?;
    let mut said = String::new();
    app.read_to_string(&mut said).await?;
    Ok(said.trim_end().to_owned())
}

/// Lets the open app take the focus. Windows gives that right to the program in
/// front and to one it started, as this launch is.
fn allow_focus() {
    #[cfg(windows)]
    // SAFETY: takes a number and no pointer.
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
        AllowSetForegroundWindow(ASFW_ANY);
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
