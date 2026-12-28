//! The one child runner: spawn a program, stream its output lines, and
//! end it at a deadline or on cancel by killing its whole process tree.
//! A precheck before the spawn tells a stale install apart from a failed
//! spawn ([`Identity`]). A program that is to outlive this process is not a
//! child of it, and [`spawn_detached`] starts it.

use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::time::{Duration, Instant};

use crate::dirs::env_path;
use crate::guard::resolved;

/// What a job that hit [`Ended::Updated`] tells the user.
pub const UPDATED: &str = "Maleficium was updated: restart it, or reconnect an agent whose \
                           session is private. An app without a window ends once its jobs do, \
                           and the agent's next message starts the new one";

/// How often the runner checks for exit, the deadline and cancel.
const POLL: Duration = Duration::from_millis(50);
/// How soon an opener that cannot open anything ends.
#[cfg(target_os = "linux")]
const OPENER_FAILS: Duration = Duration::from_millis(250);
/// How long readers may keep draining once the child is gone.
const READER_GRACE: Duration = Duration::from_secs(2);
/// Lines queued between the readers and the caller; a full queue blocks
/// the readers, and so the child's writes.
const QUEUE: usize = 1024;

/// Run before a spawn: the file that changed since start, if any.
pub type Precheck = Arc<dyn Fn() -> Option<PathBuf> + Send + Sync>;

/// One child to run, with nothing on its stdin.
#[derive(Clone)]
pub struct ChildSpec {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    /// Added to the inherited environment.
    pub env: Vec<(OsString, OsString)>,
    pub cwd: PathBuf,
    pub precheck: Option<Precheck>,
}

impl ChildSpec {
    /// `program` with no arguments, run in `cwd`.
    pub fn new(program: impl Into<PathBuf>, cwd: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            env: Vec::new(),
            cwd: cwd.into(),
            precheck: None,
        }
    }
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ended {
    Exited(ExitStatus),
    /// Killed at the deadline.
    TimedOut,
    /// Killed on cancel, or cancelled before it started.
    Cancelled,
    SpawnFailed(String),
    /// The precheck found this file changed: nothing was spawned.
    Updated(PathBuf),
}

/// Which pipe a line came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stream {
    Stdout,
    Stderr,
}

/// Stops a [`run`] from another thread. Clones share the flag.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }
    /// The run holding this token kills its child within one poll.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// Run `spec` until it exits, `deadline` passes or `cancel` fires, giving
/// each output line to `on_line` on this thread. A timeout or cancel kills
/// the child's whole tree; readers then get [`READER_GRACE`] to drain and are
/// left behind if something outside the tree still holds the pipes.
pub fn run(
    spec: &ChildSpec,
    deadline: Duration,
    cancel: &CancelToken,
    on_line: &mut dyn FnMut(Stream, &str),
) -> Ended {
    if cancel.is_cancelled() {
        return Ended::Cancelled;
    }
    if let Some(changed) = spec.precheck.as_ref().and_then(|p| p()) {
        return Ended::Updated(changed);
    }
    let (mut child, tree) = match spawn(spec) {
        Ok(c) => c,
        Err(e) => return Ended::SpawnFailed(e),
    };
    let start = Instant::now();
    let lines = readers(&mut child);
    let mut open = true;
    let killed = loop {
        // Deliver lines until this tick ends, then check.
        let tick = Instant::now() + POLL;
        loop {
            let left = tick.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            if !open {
                std::thread::sleep(left);
                break;
            }
            match lines.recv_timeout(left) {
                Ok((stream, line)) => on_line(stream, &line),
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => open = false,
            }
        }
        match tree.exited(&mut child) {
            Ok(true) => break None,
            Ok(false) => {}
            Err(e) => {
                tree.kill(&mut child);
                break Some(Ended::SpawnFailed(format!(
                    "cannot wait for {}: {e}",
                    spec.program.display()
                )));
            }
        }
        if cancel.is_cancelled() {
            tree.kill(&mut child);
            break Some(Ended::Cancelled);
        }
        if start.elapsed() >= deadline {
            tree.kill(&mut child);
            break Some(Ended::TimedOut);
        }
    };
    if let Some(ended) = killed {
        // Readers still open after the grace are left behind.
        drain(&lines, on_line);
        return ended;
    }
    if !drain(&lines, on_line) {
        // Something left in the tree holds the pipes after the child exited.
        tree.kill_after_exit();
    }
    match child.wait() {
        Ok(status) => Ended::Exited(status),
        Err(e) => Ended::SpawnFailed(format!("cannot wait for {}: {e}", spec.program.display())),
    }
}

/// Deliver lines until both readers finish or the grace runs out; whether
/// the readers finished.
fn drain(lines: &Receiver<(Stream, String)>, on_line: &mut dyn FnMut(Stream, &str)) -> bool {
    let until = Instant::now() + READER_GRACE;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        // recv_timeout still hands over a queued line at zero time left.
        if left.is_zero() {
            return false;
        }
        match lines.recv_timeout(left) {
            Ok((s, l)) => on_line(s, &l),
            Err(RecvTimeoutError::Disconnected) => return true,
            Err(RecvTimeoutError::Timeout) => return false,
        }
    }
}

/// One reader thread per pipe, both feeding the returned channel, which
/// disconnects when both pipes close.
fn readers(child: &mut Child) -> Receiver<(Stream, String)> {
    let (tx, rx) = mpsc::sync_channel(QUEUE);
    if let Some(out) = child.stdout.take() {
        read_lines(out, Stream::Stdout, tx.clone());
    }
    if let Some(err) = child.stderr.take() {
        read_lines(err, Stream::Stderr, tx);
    }
    rx
}

fn read_lines(pipe: impl Read + Send + 'static, stream: Stream, tx: SyncSender<(Stream, String)>) {
    std::thread::spawn(move || {
        let mut pipe = BufReader::new(pipe);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match pipe.read_until(b'\n', &mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let line = String::from_utf8_lossy(&buf);
            let line = line.trim_end_matches(['\n', '\r']).to_string();
            if tx.send((stream, line)).is_err() {
                break;
            }
        }
    });
}

fn spawn(spec: &ChildSpec) -> Result<(Child, Tree), String> {
    let mut cmd = command(spec);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    Tree::spawn(cmd, &spec.program)
}

fn command(spec: &ChildSpec) -> Command {
    let mut cmd = Command::new(&spec.program);
    leave_image(&mut cmd);
    cmd.args(&spec.args)
        .envs(spec.env.iter().map(|(k, v)| (k, v)))
        .current_dir(&spec.cwd)
        .stdin(Stdio::null());
    cmd
}

/// The sentence in one of the engine's `error:` lines.
pub(crate) fn error_line(line: &str) -> Option<String> {
    Some(line.strip_prefix("error:")?.trim().to_string())
}

/// Drops the paths in the AppImage this process is in, or was started from,
/// from what `cmd` inherits: its libraries and modules break the programs of
/// the system.
fn leave_image(cmd: &mut Command) {
    let (Some(image), Some(_)) = (env_path("APPDIR"), env_path("APPIMAGE")) else {
        return;
    };
    for (name, value) in std::env::vars_os() {
        match outside(&image, &value) {
            Some(rest) if rest == value => {}
            Some(rest) => _ = cmd.env(name, rest),
            None => _ = cmd.env_remove(name),
        }
    }
}

/// `value`, a path or a list of them, without what lies in `image`. `None` when
/// nothing is left.
fn outside(image: &Path, value: &OsStr) -> Option<OsString> {
    let paths = || std::env::split_paths(value);
    if !paths().any(|path| path.starts_with(image)) {
        return Some(value.to_owned());
    }
    let rest = paths().filter(|path| !path.starts_with(image) && !path.as_os_str().is_empty());
    let rest = std::env::join_paths(rest).ok()?;
    (!rest.is_empty()).then_some(rest)
}

/// Opens `target`, a file or an address, in the user's program for it. The
/// error does not name it.
#[cfg(not(target_os = "linux"))]
pub fn open_outside(target: &str) -> Result<(), String> {
    open::that_detached(target).map_err(|e| e.kind().to_string())
}

/// Opens `target`, a file or an address, in the user's program for it, with the
/// first of the system's openers that does not fail at once. The error does not
/// name it.
#[cfg(target_os = "linux")]
pub fn open_outside(target: &str) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    let mut why = None;
    for mut opener in open::commands(target) {
        leave_image(&mut opener);
        opener
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .current_dir("/");
        let mut child = match opener.spawn() {
            Ok(child) => child,
            // Not installed.
            Err(_) => continue,
        };
        let end = Instant::now() + OPENER_FAILS;
        let ended = loop {
            match child.try_wait() {
                Ok(None) if Instant::now() < end => std::thread::sleep(POLL),
                ended => break ended,
            }
        };
        match ended {
            Ok(Some(status)) if !status.success() => why = why.or(Some(status)),
            Ok(Some(_)) => return Ok(()),
            _ => {
                reap(child);
                return Ok(());
            }
        }
    }
    Err(why.map_or("no program opens it".into(), |status| status.to_string()))
}

/// Starts `spec` so that it outlives this process and whatever ends the tree
/// this process is in: in a session of its own on Unix, outside every job on
/// Windows, where a job that does not let it out is an error. It has none of
/// this process's stdio. The precheck is not asked.
///
/// A service manager that ends a whole cgroup still ends it, and so does the
/// end of a container.
pub fn spawn_detached(spec: &ChildSpec) -> Result<(), String> {
    let mut cmd = command(spec);
    cmd.stdout(Stdio::null()).stderr(Stdio::null());
    detach(cmd).map_err(|e| format!("cannot start {} on its own: {e}", spec.program.display()))
}

#[cfg(unix)]
fn detach(mut cmd: Command) -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    // SAFETY: setsid is async-signal-safe, and the closure allocates nothing.
    unsafe {
        cmd.pre_exec(|| match libc::setsid() {
            -1 => Err(std::io::Error::last_os_error()),
            _ => Ok(()),
        });
    }
    reap(cmd.spawn()?);
    Ok(())
}

/// Reaps `child` when it ends before this process does.
#[cfg(unix)]
fn reap(mut child: Child) {
    // necro-allow rust/swallowed-error: without the thread it is reaped when this process ends
    let _ = std::thread::Builder::new().spawn(move || child.wait());
}

#[cfg(windows)]
fn detach(mut cmd: Command) -> std::io::Result<()> {
    use std::io::{Error, ErrorKind};
    use std::os::windows::io::AsRawHandle;
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
    use windows_sys::Win32::System::JobObjects::IsProcessInJob;
    use windows_sys::Win32::System::Threading::{CREATE_BREAKAWAY_FROM_JOB, DETACHED_PROCESS};
    // A new process gets every handle that can be inherited, and this
    // process's own pipes can: whoever reads them would wait for its end.
    for own in [
        std::io::stdin().as_raw_handle(),
        std::io::stdout().as_raw_handle(),
        std::io::stderr().as_raw_handle(),
    ] {
        // SAFETY: takes no pointer. It fails for a handle that is not there,
        // which is not inherited either.
        unsafe { SetHandleInformation(own, HANDLE_FLAG_INHERIT, 0) };
    }
    let refused = |e| {
        Error::new(
            ErrorKind::PermissionDenied,
            format!("its job keeps it: {e}"),
        )
    };
    cmd.creation_flags(DETACHED_PROCESS | CREATE_BREAKAWAY_FROM_JOB);
    let mut child = cmd.spawn().map_err(|e| match e.kind() {
        ErrorKind::PermissionDenied => refused(e),
        _ => e,
    })?;
    // With jobs in jobs, one that lets it out may be in one that does not.
    let mut held = 0;
    // SAFETY: the handle belongs to `child`, no job means any job, and the
    // answer goes to `held`.
    let asked = unsafe { IsProcessInJob(child.as_raw_handle(), std::ptr::null_mut(), &mut held) };
    let why = match (asked, held) {
        (0, _) => Error::last_os_error(),
        (_, 0) => return Ok(()),
        _ => refused(Error::other("it is in a job around this one")),
    };
    // Fails only if it already ended, which leaves nothing to do.
    let _ = child.kill();
    Err(why)
}

/// The child's process tree, killed as one.
#[cfg(unix)]
struct Tree {
    pgid: libc::pid_t,
}

#[cfg(unix)]
impl Tree {
    /// Spawn as the leader of a new process group. `child` holds the other
    /// end of its stdin, which closes however this process ends: the engine
    /// takes that as its own end.
    fn spawn(mut cmd: Command, program: &Path) -> Result<(Child, Tree), String> {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0)
            .stdin(Stdio::piped())
            .env("MFW_ENDS_WITH_STDIN", "1");
        let child = cmd
            .spawn()
            .map_err(|e| format!("cannot start {}: {e}", program.display()))?;
        let pgid = libc::pid_t::try_from(child.id())
            .map_err(|e| format!("pid of {} out of range: {e}", program.display()))?;
        Ok((child, Tree { pgid }))
    }

    /// Whether the child has exited, leaving it unreaped so its process
    /// group id cannot be reused before [`kill_after_exit`](Self::kill_after_exit).
    #[cfg(target_os = "linux")]
    fn exited(&self, child: &mut Child) -> std::io::Result<bool> {
        // SAFETY: all-zero bytes are a valid siginfo_t.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        // SAFETY: waitid writes only into `info`; WNOWAIT leaves the child
        // waitable for `Child::wait`.
        let r = unsafe {
            libc::waitid(
                libc::P_PID,
                libc::id_t::from(child.id()),
                &raw mut info,
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            )
        };
        if r == -1 {
            let e = std::io::Error::last_os_error();
            return if e.kind() == std::io::ErrorKind::Interrupted {
                Ok(false)
            } else {
                Err(e)
            };
        }
        // With WNOHANG and nothing to report, si_pid stays zero.
        // SAFETY: si_pid is set for the SIGCHLD info waitid fills in.
        Ok(unsafe { info.si_pid() } != 0)
    }

    /// Whether the child has exited (and is reaped).
    #[cfg(not(target_os = "linux"))]
    fn exited(&self, child: &mut Child) -> std::io::Result<bool> {
        child.try_wait().map(|s| s.is_some())
    }

    /// After a normal exit, end what is left in the group.
    fn kill_after_exit(&self) {
        // Only Linux keeps the child unreaped (waitid WNOWAIT; Darwin's is
        // untrusted): elsewhere the group id may be reused, so detach.
        if cfg!(target_os = "linux") {
            self.kill_group();
        }
    }

    /// Kill every process in the group.
    fn kill_group(&self) {
        // SAFETY: a plain syscall; a negative pid names our child's group.
        unsafe {
            libc::kill(-self.pgid, libc::SIGKILL);
        }
    }

    /// Kill every process in the group, then reap the child.
    fn kill(&self, child: &mut Child) {
        self.kill_group();
        // necro-allow rust/swallowed-error: reaping our own killed child fails only if it was already reaped, which leaves nothing to do
        let _ = child.wait();
    }
}

/// The child's process tree: a job object that kills every process in it
/// when terminated or closed.
#[cfg(windows)]
struct Tree {
    job: windows_sys::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
impl Tree {
    /// Spawn with no console window, inside a new kill-on-close job.
    fn spawn(mut cmd: Command, program: &Path) -> Result<(Child, Tree), String> {
        use std::os::windows::io::AsRawHandle;
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        };
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        // SAFETY: plain Win32 calls on a handle this function owns; the
        // limit struct is zeroed (a valid value) and passed with its size.
        let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if job.is_null() {
            return Err(format!(
                "cannot start {}: {}",
                program.display(),
                std::io::Error::last_os_error()
            ));
        }
        let tree = Tree { job };
        // SAFETY: see above.
        let set = unsafe {
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if set == 0 {
            return Err(format!(
                "cannot start {}: {}",
                program.display(),
                std::io::Error::last_os_error()
            ));
        }
        cmd.creation_flags(CREATE_NO_WINDOW);
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("cannot start {}: {e}", program.display()))?;
        // A process the child starts before this assignment escapes the job.
        // SAFETY: both handles are live: the job is ours, the process
        // handle belongs to `child`.
        if unsafe { AssignProcessToJobObject(job, child.as_raw_handle()) } == 0 {
            let e = std::io::Error::last_os_error();
            // Abandoned for the error below: a failed kill or reap means
            // it already exited.
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("cannot contain {}: {e}", program.display()));
        }
        Ok((child, tree))
    }

    /// Whether the child has exited.
    fn exited(&self, child: &mut Child) -> std::io::Result<bool> {
        child.try_wait().map(|s| s.is_some())
    }

    /// After a normal exit, end what is left in the job.
    fn kill_after_exit(&self) {
        self.kill_group();
    }

    /// Terminate every process in the job.
    fn kill_group(&self) {
        // SAFETY: the job handle is live until drop.
        unsafe {
            windows_sys::Win32::System::JobObjects::TerminateJobObject(self.job, 1);
        }
    }

    /// Terminate every process in the job, then reap the child.
    fn kill(&self, child: &mut Child) {
        self.kill_group();
        // Fails only if already reaped, which leaves nothing to do.
        let _ = child.wait();
    }
}

#[cfg(windows)]
impl Drop for Tree {
    fn drop(&mut self) {
        // SAFETY: the handle is ours and closed once; kill-on-close ends
        // anything still in the job.
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.job);
        }
    }
}

/// The file this program is started from: its AppImage, or its executable.
/// Asked before an update can replace that, when Linux no longer names it.
pub fn own_program() -> std::io::Result<PathBuf> {
    let exe = resolved(&std::env::current_exe()?);
    Ok(app_image(&exe, env_path).unwrap_or(exe))
}

/// The AppImage that `exe` is in. An agent that is an AppImage itself passes on
/// variables that name its own.
fn app_image(exe: &Path, var: impl Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    let unpacked = resolved(&var("APPDIR")?);
    var("APPIMAGE").filter(|_| exe.starts_with(unpacked))
}

/// What the files a host runs from looked like when it started.
#[derive(Debug, Clone)]
pub struct Identity {
    files: Vec<(PathBuf, Stamp)>,
}

/// Length, modification time and (on unix) inode: a rename over the file
/// or a rewrite in place changes one of them.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Stamp {
    len: u64,
    mtime: Option<std::time::SystemTime>,
    #[cfg(unix)]
    ino: u64,
}

impl Stamp {
    fn of(path: &Path) -> Option<Stamp> {
        let m = std::fs::metadata(path).ok()?;
        Some(Stamp {
            len: m.len(),
            mtime: m.modified().ok(),
            #[cfg(unix)]
            ino: std::os::unix::fs::MetadataExt::ino(&m),
        })
    }
}

impl Identity {
    /// Stamp each of `paths` now, but for one that cannot be read.
    pub fn record(paths: &[&Path]) -> Identity {
        Identity {
            files: paths
                .iter()
                .filter_map(|p| Some((p.to_path_buf(), Stamp::of(p)?)))
                .collect(),
        }
    }

    /// The first recorded file that another took the place of. One that is
    /// missing or cannot be read now is not replaced: it may come back.
    pub fn changed(&self) -> Option<PathBuf> {
        self.files
            .iter()
            .find(|(p, stamp)| Stamp::of(p).is_some_and(|now| now != *stamp))
            .map(|(p, _)| p.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(target_os = "linux")]
    fn a_child_gets_no_path_in_the_app_image() {
        let left = |value: &str| outside(Path::new("/tmp/.mount_x"), OsStr::new(value));
        for (value, rest) in [
            ("/tmp/.mount_x/usr/lib/:/tmp/.mount_x//lib/:", None),
            ("/tmp/.mount_x", None),
            (
                "/tmp/.mount_x/usr/bin/:/usr/bin:/bin",
                Some("/usr/bin:/bin"),
            ),
            ("/tmp/.mount_xy/lib::/lib", Some("/tmp/.mount_xy/lib::/lib")),
            ("Adwaita:dark", Some("Adwaita:dark")),
            ("", Some("")),
        ] {
            assert_eq!(left(value), rest.map(OsString::from), "{value}");
        }
    }

    #[test]
    fn the_app_image_is_the_one_the_executable_is_in() {
        // As the system names it: a temp folder may be a link or a short name.
        let at = resolved(&crate::test_scratch::dir("app-image"));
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
}
