//! The file watcher: one `notify` thread per project, which feeds the index
//! and reports what changed and who wrote it.
//!
//! The thread resolves every batch against the project's root, re-reads the
//! index entries (`live::touch`) and reports the changes: those whose path
//! still holds what a client wrote ([`OwnWrites`]) as that client's, the rest
//! as nobody's. [`Watching::flush`] processes its pending batch on demand and
//! tells whether the thread still answers. Without a watcher the index does not
//! go stale either: its reads stat-walk the root.
//!
//! When the system says it dropped events, the index is read again and the
//! change is reported with no paths: any file may have changed. The same
//! report ends the thread once the folder it watches is no longer the one at
//! the project's path.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Weak, mpsc};
use std::time::{Duration, Instant};
use typed_path::Utf8UnixPathBuf;

use notify::event::{ModifyKind, RenameMode};
use notify::{Config, Event, EventKind, EventKindMask, RecommendedWatcher, Watcher};
use serde::Serialize;
use sha2::{Digest, Sha256};
use ts_rs::TS;

use crate::{Project, guard, live, unsaved};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum WatchChange {
    Create,
    Modify,
    Delete,
}

/// One change: the root-relative path and what happened to it.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WatchEvent {
    #[ts(as = "String")]
    pub rel: Utf8UnixPathBuf,
    pub change: WatchChange,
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
        self.mark_unknown(abs);
    }

    /// We changed `abs`, and what it holds now is not for us to say.
    pub(crate) fn mark_unknown(&mut self, abs: &Path) {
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
    // Build on this thread: a construction failure (fd exhaustion for
    // inotify) reports to the caller instead of dying silently inside one.
    // A link may lead out of the project: only its own changes count.
    // Reading changes nothing, and the watcher itself reads.
    let config = Config::default()
        .with_follow_symlinks(false)
        .with_event_kinds(EventKindMask::CORE);
    let folder_at = |root: &Path| same_file::Handle::from_path(root).ok();
    let folder = folder_at(root);
    let mut watcher = RecommendedWatcher::new(tx, config).map_err(|e| failed(&e))?;
    watcher
        .watch(root, notify::RecursiveMode::Recursive)
        .map_err(|e| failed(&e))?;
    // The watcher keeps the index current from here on, for as long as the
    // thread has `alive`.
    let alive = Arc::new(());
    live::watched_by(p, &alive);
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
            let batch = |events| {
                if folder_at(&p.root) == folder {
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
    _watcher: RecommendedWatcher,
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

fn change_of(kind: &EventKind) -> Option<WatchChange> {
    match kind {
        EventKind::Any | EventKind::Other => Some(WatchChange::Modify),
        EventKind::Create(_) => Some(WatchChange::Create),
        EventKind::Remove(_) => Some(WatchChange::Delete),
        EventKind::Modify(_) => Some(WatchChange::Modify),
        EventKind::Access(_) => None,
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
    // Collapse the burst to the latest change per path (order: first seen).
    let mut order: Vec<String> = Vec::new();
    let mut kinds: HashMap<String, WatchChange> = HashMap::new();
    // Folders that changed only in what they hold, which has its own events, and
    // files that changed only in their permissions or times. The index still
    // looks at them, but they are not shown.
    let mut quiet: Vec<String> = Vec::new();
    let mut note = |rel: String, change: WatchChange| {
        if !kinds.contains_key(&rel) {
            order.push(rel.clone());
        }
        kinds.insert(rel, change);
    };
    for ev in events.iter().flatten() {
        // A rename names both sides: the source left, the target arrived.
        // `touch` below is content-driven, so the kinds only tune the UI.
        if matches!(
            ev.kind,
            EventKind::Modify(ModifyKind::Name(RenameMode::Both))
        ) {
            let mut rels = ev.paths.iter().filter_map(|p| live::rel_of(root, p));
            match (rels.next(), rels.next()) {
                (Some(from), Some(to)) => {
                    note(from, WatchChange::Delete);
                    note(to, WatchChange::Create);
                }
                (Some(only), None) => {
                    note(only, WatchChange::Modify);
                }
                _ => {}
            }
            continue;
        }
        let Some(change) = change_of(&ev.kind) else {
            continue;
        };
        let renames = matches!(ev.kind, EventKind::Modify(ModifyKind::Name(_)));
        let modifies = matches!(ev.kind, EventKind::Modify(_)) && !renames;
        let same_text = matches!(ev.kind, EventKind::Modify(ModifyKind::Metadata(_)));
        for rel in ev.paths.iter().filter_map(|p| live::rel_of(root, p)) {
            let is_dir = |m: std::fs::Metadata| m.is_dir();
            let folder = || root.join(&rel).symlink_metadata().is_ok_and(is_dir);
            if same_text || modifies && folder() {
                quiet.push(rel);
                continue;
            }
            // A lone rename side still reads as what it is: a source that
            // no longer resolves, or a target that just appeared.
            let change = match (&ev.kind, &change) {
                (EventKind::Modify(ModifyKind::Name(RenameMode::From)), _) => WatchChange::Delete,
                (EventKind::Modify(ModifyKind::Name(RenameMode::To)), _) => WatchChange::Create,
                _ => change,
            };
            note(rel, change);
        }
    }
    if order.is_empty() && quiet.is_empty() {
        return;
    }
    // Every change, hidden ones included, is what the disk now holds.
    let changed: BTreeSet<_> = order.iter().chain(&quiet).collect();
    let abs: Vec<String> = changed
        .into_iter()
        .map(|rel| root.join(rel).to_string_lossy().into_owned())
        .collect();
    live::touch(p, &abs);
    // Hidden paths (build outputs, version control) are never shown, so a
    // change there is nothing to react to.
    order.retain(|rel| !rel.split('/').any(crate::fs::is_hidden_name));
    let mut by_writer: BTreeMap<Option<u64>, Vec<WatchEvent>> = BTreeMap::new();
    for rel in order {
        if let Some(change) = kinds.remove(&rel) {
            let abs = root.join(&rel);
            // The events of a file removed and made again can come in any order.
            let change = match change {
                WatchChange::Delete if abs.symlink_metadata().is_ok() => WatchChange::Modify,
                other => other,
            };
            let changes = by_writer.entry(own.writer(&abs)).or_default();
            let rel = Utf8UnixPathBuf::from(rel);
            changes.push(WatchEvent { rel, change });
        }
    }
    for (writer, changes) in by_writer {
        on_change(writer, changes);
    }
}
