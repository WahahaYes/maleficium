//! The file watcher: one `notify` thread per project, which feeds the index
//! and reports what changed and who wrote it.
//!
//! The thread resolves every batch against the project's root, re-reads the
//! index entries (`live::touch`) and reports the changes: those whose path
//! still holds what a client wrote ([`OwnWrites`]) as that client's, the rest
//! as nobody's. [`Watching::flush`] processes its pending batch on demand and
//! tells whether the thread still answers. Where the system cannot watch, the
//! files are looked at every few seconds. The index does not go stale then, nor
//! without a watcher: its reads stat-walk the root.
//!
//! When the system says it dropped events, the index is read again and the
//! change is reported with no paths: any file may have changed. The same
//! report ends the thread once the folder it watches is no longer the one at
//! the project's path, or has no watch for a new folder.

use std::collections::{BTreeMap, HashMap};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Weak, mpsc};
use std::time::{Duration, Instant};
use typed_path::Utf8UnixPathBuf;

use notify::RecursiveMode::Recursive;
use notify::event::ModifyKind;
use notify::{
    Config, ErrorKind, Event, EventKind, EventKindMask, PollWatcher, RecommendedWatcher, Watcher,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use ts_rs::TS;

use crate::{Project, guard, live, unsaved};

/// One change: a file or folder, by its root-relative path.
#[derive(Debug, Clone, Serialize, TS)]
pub struct WatchEvent {
    #[ts(as = "String")]
    pub rel: Utf8UnixPathBuf,
    /// Nothing is there now.
    pub deleted: bool,
}

/// What a path should hold after our write: a content hash, a directory, or
/// absent. Echo matching is content-based, never time-based: a save can
/// echo late or repeatedly without false alarms, and an external edit
/// landing right after a save is never swallowed.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Sig {
    File(String),
    Dir,
    Absent,
}

/// Expected disk state by normalized absolute path, each with the client that
/// left it. A clone shares the record, and marks its writes as its client's.
#[derive(Clone, Default)]
pub struct OwnWrites {
    left: Arc<Mutex<Left>>,
    pub(crate) client: u64,
}

type Left = HashMap<String, (Sig, u64)>;

/// The record, held while a client changes the disk and marks what it changed:
/// the watcher judges no path meanwhile. The end of it has the project's index
/// read what changed, before the watcher tells of it.
pub struct Changing<'a> {
    // Dropped first, so no other write waits for the index.
    left: MutexGuard<'a, Left>,
    changed: Changed<'a>,
    client: u64,
}

/// The paths a client changed in a project, which its index reads on drop.
struct Changed<'a> {
    p: &'a Project,
    paths: Vec<String>,
}

impl Drop for Changed<'_> {
    fn drop(&mut self) {
        let Self { p, paths } = self;
        live::touch(p, paths);
    }
}

/// A project's watcher thread, which stops when this is dropped.
pub struct Watching {
    inbox: mpsc::Sender<Msg>,
    /// Lives as long as the thread watches.
    alive: Weak<()>,
}

/// What a watcher thread receives: a raw event, a flush to answer once its
/// pending batch is processed, or the end.
enum Msg {
    Event(Result<Event, notify::Error>),
    Flush(mpsc::Sender<()>),
    Stop,
}

/// How often the files are looked at where the system cannot watch them.
const POLL_EVERY: Duration = Duration::from_secs(5);
/// A batch collects for this long from its first raw event.
const DEBOUNCE_MS: u64 = 250;

/// Map key for an absolute path: rebuilt from its components, so a rename
/// target the OS reports with `/` matches the `\`-joined mark on Windows
/// (where case is folded too).
fn key_of(abs: &Path) -> String {
    let s = abs
        .components()
        .collect::<PathBuf>()
        .to_string_lossy()
        .into_owned();
    #[cfg(windows)]
    {
        s.to_lowercase()
    }
    #[cfg(not(windows))]
    {
        s
    }
}

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn sig_of(path: &Path) -> Sig {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => Sig::Dir,
        Ok(m) if m.is_file() => match std::fs::read(path) {
            Ok(b) => Sig::File(hex(&b)),
            Err(_) => Sig::Absent,
        },
        _ => Sig::Absent,
    }
}

impl OwnWrites {
    /// The same record, for what `client` writes.
    pub fn by(&self, client: u64) -> Self {
        Self {
            client,
            ..self.clone()
        }
    }

    fn left(&self) -> MutexGuard<'_, Left> {
        crate::lock(&self.left)
    }

    /// The one way to change files of `p`: those at `paths`, each a file or a
    /// folder with all in it. Refused while another client has unsaved text
    /// there. Taken before what the files hold is read, and held until the change
    /// is marked.
    pub(crate) fn changing<'a>(
        &'a self,
        p: &'a Project,
        paths: &[&Path],
    ) -> Result<Changing<'a>, String> {
        let left = self.left();
        unsaved::spare(p, self.client, paths)?;
        Ok(Changing {
            left,
            changed: Changed {
                p,
                paths: Vec::new(),
            },
            client: self.client,
        })
    }

    /// The client that left `abs` as it still is on disk. Where the disk
    /// ignores letter case, a name from before a rename still opens the file,
    /// so what was left under the name it has now counts too.
    fn writer(&self, abs: &Path) -> Option<u64> {
        self.left_as_is(abs).or_else(|| {
            let own = guard::canonicalize(abs).ok()?;
            (!abs.is_symlink() && own != abs)
                .then(|| self.left_as_is(&own))
                .flatten()
        })
    }

    /// The client that left what `abs` holds, under that very name; drops the
    /// record when it holds something else.
    fn left_as_is(&self, abs: &Path) -> Option<u64> {
        let key = key_of(abs);
        let mut left = self.left();
        let (sig, client) = left.get(&key)?;
        if sig_of(abs) == *sig {
            return Some(*client);
        }
        left.remove(&key);
        None
    }
}

impl Changing<'_> {
    fn mark(&mut self, abs: &Path, sig: Sig) {
        self.left.insert(key_of(abs), (sig, self.client));
        self.changed.paths.push(abs.to_string_lossy().into_owned());
    }

    /// We wrote `bytes` to `abs`.
    pub(crate) fn mark_written(&mut self, abs: &Path, bytes: &[u8]) {
        self.mark(abs, Sig::File(hex(bytes)));
    }

    /// We removed `abs`.
    pub(crate) fn mark_removed(&mut self, abs: &Path) {
        self.mark(abs, Sig::Absent);
    }

    /// An own change we did not write byte by byte: record what `abs` holds now.
    pub(crate) fn mark_settled(&mut self, abs: &Path) {
        self.mark(abs, sig_of(abs));
    }
}

/// Watch the project: a thread feeds the index and calls `on_change` with
/// each batch's changes, once for each client that wrote some of them and once
/// for those from outside (`None`). No changes at all from outside means that
/// some were missed.
pub fn start(
    p: &Project,
    own: &OwnWrites,
    on_change: impl Fn(Option<u64>, Vec<WatchEvent>) + Send + 'static,
) -> Result<Watching, String> {
    let root = &p.root;
    let failed = |e: &dyn std::fmt::Display| format!("watch failed for {}: {e}", root.display());
    if !root.is_dir() {
        return Err(format!("project root not a directory: {}", root.display()));
    }
    let (inbox, rx) = mpsc::channel::<Msg>();
    let tx = inbox.clone();
    let tx = move |e: Result<Event, notify::Error>| {
        // necro-allow rust/swallowed-error: the thread left (stopped), so nobody wants the event
        let _ = tx.send(Msg::Event(e));
    };
    // A link may lead out of the project: only its own changes count.
    // Reading changes nothing, and the watcher itself reads.
    let config = Config::default()
        .with_follow_symlinks(false)
        .with_event_kinds(EventKindMask::CORE)
        .with_poll_interval(POLL_EVERY);
    let folder_at = |root: &Path| same_file::Handle::from_path(root).ok();
    let folder = folder_at(root);
    let by_system = RecommendedWatcher::new(tx.clone(), config.clone()).and_then(|mut watcher| {
        watcher.watch(root, Recursive)?;
        Ok(Box::new(watcher) as Box<dyn Watcher + Send>)
    });
    // Linux gives each user only so many watches, and one takes a watch for each folder.
    let polls = by_system.is_err();
    let watcher = by_system.or_else(|_| {
        let at = root.to_path_buf();
        let tx = move |e: Result<Event, notify::Error>| {
            // Each look tells again of a folder in it that cannot be read.
            if e.is_ok() || !at.is_dir() {
                tx(e);
            }
        };
        let mut watcher = PollWatcher::new(tx, config).map_err(|e| failed(&e))?;
        watcher.watch(root, Recursive).map_err(|e| failed(&e))?;
        Ok::<_, String>(Box::new(watcher) as Box<dyn Watcher + Send>)
    })?;
    // The watcher keeps the index current from here on, for as long as the
    // thread has `alive`.
    let alive = Arc::new(());
    // A poll comes seconds late, so meanwhile the index looks at the disk itself.
    if !polls {
        live::watched_by(p, &alive);
    }
    let watching = Watching {
        inbox,
        alive: Arc::downgrade(&alive),
    };
    let (watched, own) = (p.clone(), own.clone());
    std::thread::Builder::new()
        .name(format!("maleficium-watch-{}", p.id))
        .spawn(move || {
            let p = &watched;
            let mut alive = Some(alive);
            // A folder came for which there is no watch left: the next watcher polls.
            let is_full = |e: &notify::Error| matches!(e.kind, ErrorKind::MaxFilesWatch);
            let batch = |events: Vec<Result<Event, _>>| {
                let is_full = events.iter().filter_map(|e| e.as_ref().err()).any(is_full);
                if folder_at(&p.root) == folder && !is_full {
                    process_batch(p, &own, &on_change, events);
                    return ControlFlow::Continue(());
                }
                drop(alive.take());
                on_change(None, Vec::new());
                ControlFlow::Break(())
            };
            run_loop(batch, rx, watcher)
        })
        .map_err(|e| failed(&e))?;
    Ok(watching)
}

impl Watching {
    /// Whether it hears nothing more: the folder it watched went away, or its
    /// thread failed.
    pub fn ended(&self) -> bool {
        self.alive.strong_count() == 0
    }

    /// Process the pending batch now. False when the watcher has ended or did
    /// not answer.
    pub fn flush(&self) -> bool {
        let (ack, acked) = mpsc::channel();
        self.inbox.send(Msg::Flush(ack)).is_ok()
            && acked.recv_timeout(Duration::from_secs(2)).is_ok()
    }
}

impl Drop for Watching {
    fn drop(&mut self) {
        // necro-allow rust/swallowed-error: a thread that already left needs no stop
        let _ = self.inbox.send(Msg::Stop);
    }
}

/// Collects events for [`DEBOUNCE_MS`], then gives them to `batch`, which says
/// whether the watch goes on.
fn run_loop(
    mut batch: impl FnMut(Vec<Result<Event, notify::Error>>) -> ControlFlow<()>,
    rx: mpsc::Receiver<Msg>,
    _watcher: Box<dyn Watcher + Send>,
) {
    let mut pending = Vec::new();
    let mut since = Instant::now();
    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(Msg::Event(ev)) => {
                if pending.is_empty() {
                    since = Instant::now();
                }
                pending.push(ev);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Ok(Msg::Flush(ack)) => {
                if batch(std::mem::take(&mut pending)).is_break() {
                    break;
                }
                // necro-allow rust/swallowed-error: a flush that gave up waiting has no one to tell
                let _ = ack.send(());
            }
            Ok(Msg::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        let due = !pending.is_empty() && since.elapsed() >= Duration::from_millis(DEBOUNCE_MS);
        if due && batch(std::mem::take(&mut pending)).is_break() {
            break;
        }
    }
}

/// Apply one batch.
fn process_batch(
    p: &Project,
    own: &OwnWrites,
    on_change: &impl Fn(Option<u64>, Vec<WatchEvent>),
    events: Vec<Result<Event, notify::Error>>,
) {
    let root = &p.root;
    let missed = |e: &Result<Event, _>| e.as_ref().map_or(true, Event::need_rescan);
    let missed = events.iter().any(missed);
    if missed {
        live::walk_again(p);
        on_change(None, Vec::new());
    }
    // Whether each path is shown. The index looks at all of them, but a folder that
    // changed only in what it holds, which has its own events, and a file that changed
    // only in its permissions or times are not shown.
    let mut changed: BTreeMap<String, bool> = BTreeMap::new();
    for ev in events.iter().flatten() {
        let (is_quiet, in_place) = match ev.kind {
            EventKind::Access(_) => continue,
            EventKind::Modify(ModifyKind::Metadata(_)) => (true, true),
            EventKind::Modify(ModifyKind::Name(_)) => (false, false),
            EventKind::Modify(_) => (false, true),
            _ => (false, false),
        };
        for rel in ev.paths.iter().filter_map(|p| live::rel_of(root, p)) {
            let is_folder = || (root.join(&rel).symlink_metadata()).is_ok_and(|m| m.is_dir());
            let is_shown = !is_quiet && !(in_place && is_folder());
            *changed.entry(rel).or_default() |= is_shown;
        }
    }
    if changed.is_empty() {
        return;
    }
    live::touch(p, &changed.keys().collect::<Vec<_>>());
    // Hidden paths (build outputs, version control) are never shown, so a
    // change there is nothing to react to.
    let shown = changed
        .into_iter()
        .filter(|(rel, is_shown)| *is_shown && !rel.split('/').any(crate::fs::is_hidden_name));
    let mut by_writer: BTreeMap<Option<u64>, Vec<WatchEvent>> = BTreeMap::new();
    for (rel, _) in shown {
        let abs = root.join(&rel);
        let change = WatchEvent {
            deleted: abs.symlink_metadata().is_err(),
            rel: rel.into(),
        };
        by_writer.entry(own.writer(&abs)).or_default().push(change);
    }
    for (writer, changes) in by_writer {
        on_change(writer, changes);
    }
}
