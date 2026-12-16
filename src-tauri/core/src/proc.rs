//! The one child runner: spawn a program, stream its output lines, and
//! end it at a deadline or on cancel by killing its whole process tree.
//! A precheck before the spawn tells a stale install apart from a failed
//! spawn ([`Identity`]).

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::time::{Duration, Instant};

/// What a job that hit [`Ended::Updated`] tells the user.
pub const UPDATED: &str = "Maleficium was updated while running: restart it";

/// How often the runner checks for exit, the deadline and cancel.
const POLL: Duration = Duration::from_millis(50);
/// How long readers may keep draining once the child is gone.
const READER_GRACE: Duration = Duration::from_secs(2);
/// Lines queued between the readers and the caller; a full queue blocks
/// the readers, and so the child's writes.
const QUEUE: usize = 1024;

/// Run before a spawn: the file that changed since start, if any.
pub type Precheck = Arc<dyn Fn() -> Option<PathBuf> + Send + Sync>;

/// One child to run.
#[derive(Clone)]
pub struct ChildSpec {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    /// Added to the inherited environment.
    pub env: Vec<(OsString, OsString)>,
    pub cwd: PathBuf,
    /// Written to the child's stdin, which is then closed; `None` gives
    /// it no stdin.
    pub stdin: Option<Vec<u8>>,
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
            stdin: None,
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
    /// Killed because `on_line` had what it needed and broke.
    Stopped,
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
/// each output line to `on_line` on this thread until it breaks. A timeout,
/// cancel or break kills the child's whole tree; readers then get
/// [`READER_GRACE`] to drain and are left behind if something outside the
/// tree still holds the pipes.
pub fn run(
    spec: &ChildSpec,
    deadline: Duration,
    cancel: &CancelToken,
    on_line: &mut dyn FnMut(Stream, &str) -> ControlFlow<()>,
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
    if let (Some(bytes), Some(mut stdin)) = (spec.stdin.clone(), child.stdin.take()) {
        std::thread::spawn(move || {
            // necro-allow rust/swallowed-error: a failed write means the child exited or closed stdin; its exit status says what happened
            let _ = stdin.write_all(&bytes);
        });
    }
    let mut open = true;
    let mut stopped = false;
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
                Ok((stream, line)) => {
                    if on_line(stream, &line).is_break() {
                        stopped = true;
                        break;
                    }
                }
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => open = false,
            }
        }
        if stopped {
            tree.kill(&mut child);
            break Some(Ended::Stopped);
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
        // After a break the caller wants no more lines; otherwise readers
        // still open after the grace are left behind.
        if !stopped {
            drain(&lines, on_line);
        }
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

/// Deliver lines until both readers finish, the grace runs out or `on_line`
/// breaks; whether the readers finished.
fn drain(
    lines: &Receiver<(Stream, String)>,
    on_line: &mut dyn FnMut(Stream, &str) -> ControlFlow<()>,
) -> bool {
    let until = Instant::now() + READER_GRACE;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        // recv_timeout still hands over a queued line at zero time left.
        if left.is_zero() {
            return false;
        }
        match lines.recv_timeout(left) {
            Ok((s, l)) => {
                if on_line(s, &l).is_break() {
                    return false;
                }
            }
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
    let mut cmd = Command::new(&spec.program);
    cmd.args(&spec.args)
        .envs(spec.env.iter().map(|(k, v)| (k, v)))
        .current_dir(&spec.cwd)
        .stdin(if spec.stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    Tree::spawn(cmd, &spec.program)
}

/// The child's process tree, killed as one.
#[cfg(unix)]
struct Tree {
    pgid: libc::pid_t,
}

#[cfg(unix)]
impl Tree {
    /// Spawn as the leader of a new process group.
    fn spawn(mut cmd: Command, program: &Path) -> Result<(Child, Tree), String> {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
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

/// What the files a host runs from looked like when it started.
#[derive(Debug, Clone)]
pub struct Identity {
    files: Vec<(PathBuf, Option<Stamp>)>,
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
    /// Stamp each of `paths` now.
    pub fn record(paths: &[&Path]) -> Identity {
        Identity {
            files: paths
                .iter()
                .map(|p| (p.to_path_buf(), Stamp::of(p)))
                .collect(),
        }
    }

    /// The first recorded file whose stamp differs now, or that is gone.
    pub fn changed(&self) -> Option<PathBuf> {
        self.files
            .iter()
            .find(|(p, stamp)| Stamp::of(p) != *stamp)
            .map(|(p, _)| p.clone())
    }
}
