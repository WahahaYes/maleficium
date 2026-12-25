//! The file watcher: one `notify` thread per project, which feeds the index
//! and reports what changed and who wrote it.
//!
//! The thread resolves every batch against the project's root, re-reads the
//! index entries (`live::touch`) and reports the changes: those whose path
//! still holds what a client wrote ([`OwnWrites`]) as that client's, the rest
//! as nobody's. Each thread also records when it last saw a shown path
//! change, and [`Watching::flush`] processes its pending batch on demand, so a
//! caller can tell whether anything changed since a given time. Without a
//! watcher the index does not go stale either: its reads stat-walk the root.
//!
//! When the system says it dropped events, the index is read again and the
//! change is reported with no paths: any file may have changed. The same
//! report ends the thread once the folder it watches is no longer the one at
//! the project's path.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::time::{Duration, Instant, SystemTime};
use typed_path::Utf8UnixPathBuf;

use notify::event::{ModifyKind, RenameMode};
use notify::{Config, Event, EventKind, EventKindMask, RecommendedWatcher, Watcher};
use serde::Serialize;
use sha2::{Digest, Sha256};
use ts_rs::TS;

use crate::live::{self, Indexes};
use crate::{Project, guard};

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
/// The indexes given to `new` learn of a change at its end, before the watcher
/// tells of it.
#[derive(Clone, Default)]
pub struct OwnWrites {
    left: Arc<Mutex<Left>>,
    indexes: Indexes,
    client: u64,
}

type Left = HashMap<String, (Sig, u64)>;

/// The record, held while a client changes the disk and marks what it changed:
/// the watcher judges no path meanwhile. The end of it has the index read what
/// changed.
pub struct Changing<'a> {
    // Dropped first, so no other write waits for the index.
    left: MutexGuard<'a, Left>,
    changed: Changed<'a>,
    client: u64,
}

/// The paths a client changed in a project, which its index reads on drop.
struct Changed<'a> {
    p: &'a Project<'a>,
    indexes: &'a Indexes,
    paths: Vec<String>,
}

impl Drop for Changed<'_> {
    fn drop(&mut self) {
        let Self { p, indexes, paths } = self;
        if let Err(e) = live::touch(p, indexes, paths) {
            eprintln!("index for {} missed {} changes: {e}", p.id, paths.len());
        }
    }
}

/// A project's watcher thread, which stops when this is dropped.
pub struct Watching {
    inbox: mpsc::Sender<Msg>,
    ended: Arc<AtomicBool>,
}

/// What a watcher thread receives: a raw event, a flush to answer, once its
/// pending batch is processed, with when it last saw a shown path change (its
/// start, before any), or the end.
enum Msg {
    Event(Result<Event, notify::Error>),
    Flush(mpsc::Sender<SystemTime>),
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
    /// An empty record, whose writes `indexes` learn of.
    pub fn new(indexes: &Indexes) -> Self {
        Self {
            indexes: indexes.clone(),
            ..Self::default()
        }
    }

    /// The same record, for what `client` writes.
    pub fn by(&self, client: u64) -> Self {
        Self {
            client,
            ..self.clone()
        }
    }

    fn left(&self) -> MutexGuard<'_, Left> {
        self.left.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Taken before the checks that a change to `p` on disk rests on, and held
    /// until the change is marked.
    pub fn changing<'a>(&'a self, p: &'a Project<'a>) -> Changing<'a> {
        Changing {
            left: self.left(),
            changed: Changed {
                p,
                indexes: &self.indexes,
                paths: Vec::new(),
            },
            client: self.client,
        }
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
    pub fn mark_written(&mut self, abs: &Path, bytes: &[u8]) {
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
    indexes: &Indexes,
    on_change: impl Fn(Option<u64>, Vec<WatchEvent>) + Send + 'static,
) -> Result<Watching, String> {
    let (root_id, root) = (p.id, &p.root);
    let failed = |e: &dyn std::fmt::Display| format!("watch failed for {}: {e}", root.display());
    live::set_watched(indexes, root_id, false);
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
    let started = SystemTime::now();
    let (thread_root, dirs) = (root.clone(), p.dirs.clone());
    let (own, thread_indexes) = (own.clone(), indexes.clone());
    let ended = Arc::new(AtomicBool::new(false));
    let over = ended.clone();
    std::thread::Builder::new()
        .name(format!("maleficium-watch-{root_id}"))
        .spawn(move || {
            let p = Project {
                id: root_id,
                root: thread_root,
                dirs: &dirs,
            };
            // The watcher keeps the index current from here on, so reads skip
            // the stat walk.
            live::set_watched(&thread_indexes, p.id, true);
            let batch = |events| {
                if folder_at(&p.root) == folder {
                    let changed = process_batch(&p, &own, &thread_indexes, &on_change, events);
                    return ControlFlow::Continue(changed);
                }
                live::set_watched(&thread_indexes, p.id, false);
                over.store(true, Ordering::Release);
                on_change(None, Vec::new());
                ControlFlow::Break(())
            };
            run_loop(batch, started, rx, watcher)
        })
        .map_err(|e| failed(&e))?;
    Ok(Watching { inbox, ended })
}

impl Watching {
    /// Whether the folder it watched went away, so that it hears nothing more.
    pub fn ended(&self) -> bool {
        self.ended.load(Ordering::Acquire)
    }

    /// Process the pending batch now and return when the watcher last saw a
    /// shown path change; `None` when it has ended or did not answer.
    pub fn flush(&self) -> Option<SystemTime> {
        let (ack, acked) = mpsc::channel();
        self.inbox.send(Msg::Flush(ack)).ok()?;
        acked.recv_timeout(Duration::from_secs(2)).ok()
    }
}

impl Drop for Watching {
    fn drop(&mut self) {
        // necro-allow rust/swallowed-error: a thread that already left needs no stop
        let _ = self.inbox.send(Msg::Stop);
    }
}

/// Collects events for [`DEBOUNCE_MS`], then gives them to `batch`, which says
/// whether a shown path changed, or that the watch is over.
fn run_loop(
    batch: impl Fn(Vec<Result<Event, notify::Error>>) -> ControlFlow<(), bool>,
    started: SystemTime,
    rx: mpsc::Receiver<Msg>,
    _watcher: RecommendedWatcher,
) {
    let mut pending = Vec::new();
    let mut since = Instant::now();
    let mut last_change = started;
    let mut process = |pending: &mut Vec<_>| {
        if batch(std::mem::take(pending))? {
            last_change = SystemTime::now();
        }
        ControlFlow::Continue(last_change)
    };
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
                let ControlFlow::Continue(changed) = process(&mut pending) else {
                    break;
                };
                // necro-allow rust/swallowed-error: a flush that gave up waiting has no one to tell
                let _ = ack.send(changed);
            }
            Ok(Msg::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        let due = !pending.is_empty() && since.elapsed() >= Duration::from_millis(DEBOUNCE_MS);
        if due && process(&mut pending).is_break() {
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

/// Apply one batch; true when it changed a shown path, or may have.
fn process_batch(
    p: &Project,
    own: &OwnWrites,
    indexes: &Indexes,
    on_change: &impl Fn(Option<u64>, Vec<WatchEvent>),
    events: Vec<Result<Event, notify::Error>>,
) -> bool {
    let (root_id, root) = (p.id, &p.root);
    let missed = |e: &Result<Event, _>| e.as_ref().map_or(true, Event::need_rescan);
    let missed = events.iter().any(missed);
    if missed {
        live::walk_again(indexes, root_id);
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
        return missed;
    }
    // Every change, hidden ones included, is what the disk now holds.
    let changed: BTreeSet<_> = order.iter().chain(&quiet).collect();
    let abs: Vec<String> = changed
        .into_iter()
        .map(|rel| root.join(rel).to_string_lossy().into_owned())
        .collect();
    if let Err(e) = live::touch(p, indexes, &abs) {
        eprintln!("index for {root_id} missed {} changes: {e}", abs.len());
    }
    // Hidden paths (build outputs, version control) are never shown, so a
    // change there is nothing to react to.
    order.retain(|rel| !rel.split('/').any(crate::fs::is_hidden_name));
    let shown = !order.is_empty();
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
    shown || missed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_scratch::project;
    use typed_path::Utf8UnixPath;

    /// Who changed which file.
    type Heard = Vec<(Option<u64>, String)>;

    /// Notes what a watcher reports; missed changes as one of no file.
    fn hear_in(heard: Arc<Mutex<Heard>>) -> impl Fn(Option<u64>, Vec<WatchEvent>) {
        move |by, changes| {
            let mut heard = heard.lock().unwrap();
            if changes.is_empty() {
                heard.push((by, String::new()));
            }
            heard.extend(changes.into_iter().map(|c| (by, c.rel.to_string())));
        }
    }

    /// Waits until it is `done` or the budget runs out.
    fn wait(done: impl Fn() -> bool) {
        for _ in 0..50 {
            if done() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// The registries of one session, and what its watcher reported.
    #[derive(Default)]
    struct Session {
        own: OwnWrites,
        indexes: Indexes,
        heard: Arc<Mutex<Heard>>,
    }

    impl Session {
        fn start(&self, p: &Project) -> Watching {
            let heard = self.heard.clone();
            start(p, &self.own, &self.indexes, hear_in(heard)).unwrap()
        }

        /// Everything heard, once the change of `rel` by `by` is among it or
        /// the budget runs out (watcher threads and OS event delivery are
        /// timing, not logic).
        fn hear(&self, by: Option<u64>, rel: &str) -> Heard {
            let want = (by, rel.to_owned());
            wait(|| self.heard.lock().unwrap().contains(&want));
            self.heard.lock().unwrap().clone()
        }

        fn save(&self, p: &Project, by: u64, rel: &str, text: &[u8], base: Option<&[u8]>) {
            crate::fs::save(p, &self.own.by(by), Utf8UnixPath::new(rel), text, base).unwrap();
        }

        fn is_echo(&self, abs: &Path) -> bool {
            self.own.writer(abs).is_some()
        }

        fn assert_indexed(&self, p: &Project, rel: &str, text: &str) {
            let held = || {
                let text = |l: &live::Live| l.index.get(rel).unwrap().text.map(str::to_owned);
                live::with(p, &self.indexes, text).unwrap()
            };
            // A write told in two reports is in the index after the second.
            wait(|| held().as_deref() == Some(text));
            assert_eq!(held().as_deref(), Some(text));
        }
    }

    #[test]
    fn an_echo_is_a_recorded_write_removal_or_settle_and_nothing_else() {
        let s = &Session::default();
        let (p, dir) = &project("watch-echo", &[]);
        let abs = dir.join("a.tex");
        // A save's echoes are suppressed however many arrive.
        std::fs::write(&abs, "mine").unwrap();
        s.own.changing(p).mark_written(&abs, b"mine");
        assert!(s.is_echo(&abs));
        assert!(s.is_echo(&abs));
        // An external edit right after it is reported, and the record is
        // gone: later events on this path are external too.
        std::fs::write(&abs, "theirs").unwrap();
        assert!(!s.is_echo(&abs));
        std::fs::write(&abs, "mine").unwrap();
        assert!(!s.is_echo(&abs));
        // One checked in the middle of a write is judged once that is marked.
        let own = s.own.by(7);
        let mut changing = own.changing(p);
        std::fs::write(&abs, "mo").unwrap();
        let (checks, checking) = mpsc::channel();
        let writer = std::thread::scope(|on| {
            let check = on.spawn(|| {
                checks.send(()).unwrap();
                s.own.writer(&abs)
            });
            checking.recv().unwrap();
            std::fs::write(&abs, "more").unwrap();
            changing.mark_written(&abs, b"more");
            drop(changing);
            check.join().unwrap()
        });
        assert_eq!(writer, Some(7));
        // An unrecorded path is never an echo.
        std::fs::write(dir.join("b.tex"), "x").unwrap();
        assert!(!s.is_echo(&dir.join("b.tex")));
        // A removal matches an absent path only.
        let old = dir.join("old.tex");
        s.own.changing(p).mark_removed(&old);
        assert!(s.is_echo(&old));
        std::fs::write(&old, "recreated elsewhere").unwrap();
        assert!(!s.is_echo(&old));
        // A settled path is recorded from what the disk holds.
        std::fs::write(dir.join("new.tex"), "moved content").unwrap();
        s.own.changing(p).mark_settled(&dir.join("new.tex"));
        assert!(s.is_echo(&dir.join("new.tex")));
        // A rename that only changes letter case is an echo under both names,
        // though the old one may still open the file. An edit after it is not.
        let [from, to] = ["new.tex", "New.tex"].map(Utf8UnixPath::new);
        crate::fs::rename_path(p, &s.own, from, to).unwrap();
        for name in [from, to, from] {
            assert!(s.is_echo(&dir.join(name.as_str())), "{name}");
        }
        std::fs::write(dir.join("New.tex"), "theirs").unwrap();
        for name in [from, to] {
            let gone = !dir.join(name.as_str()).exists();
            assert_eq!(s.is_echo(&dir.join(name.as_str())), gone, "{name}");
        }
    }

    /// Each change is reported as its writer's while the disk holds what that
    /// client left, else as from outside, and the index learns them all, those
    /// the system missed too.
    #[test]
    fn a_watcher_reports_each_change_with_its_writer_and_feeds_the_index() {
        let s = &Session::default();
        let (p, dir) = &project("watch-live", &[]);
        let watching = s.start(p);
        s.save(p, 7, "a.tex", b"mine", None);
        s.save(p, 7, "a.tex", b"mine 2", Some(b"mine"));
        let saved = (Some(7), "a.tex".to_owned());
        let mut heard = s.hear(Some(7), "a.tex");
        heard.dedup();
        assert_eq!(heard, std::slice::from_ref(&saved));
        s.assert_indexed(p, "a.tex", "mine 2");
        s.heard.lock().unwrap().clear();
        std::fs::write(dir.join("a.tex"), "theirs").unwrap();
        s.save(p, 8, "b.tex", b"eight's", None);
        s.hear(None, "a.tex");
        let heard = s.hear(Some(8), "b.tex");
        // The save may be told again until the file holds something else.
        let mut heard: Heard = heard.into_iter().skip_while(|h| *h == saved).collect();
        heard.sort();
        heard.dedup();
        let want = [(None, "a.tex".to_owned()), (Some(8), "b.tex".to_owned())];
        assert_eq!(heard, want);
        s.assert_indexed(p, "a.tex", "theirs");
        drop(watching);
        let batch = |events| {
            // The watcher may still be reporting its last batch elsewhere.
            let heard = Arc::<Mutex<Heard>>::default();
            let changed = process_batch(p, &s.own, &s.indexes, &hear_in(heard.clone()), events);
            assert!(changed);
            heard.lock().unwrap().clone()
        };
        let dropped = Event::new(EventKind::Other).set_flag(notify::event::Flag::Rescan);
        // Of different lengths: two writes in one tick of the file clock look
        // alike to the walk otherwise.
        for (notice, text) in [
            (Ok(dropped), "not reported"),
            (Err(notify::Error::generic("lost")), "nor this"),
        ] {
            std::fs::write(dir.join("a.tex"), text).unwrap();
            assert_eq!(batch(vec![notice]), [(None, String::new())]);
            s.assert_indexed(p, "a.tex", text);
        }
        // A file made again is there, whichever event of it came last.
        let removed = Event::new(EventKind::Remove(notify::event::RemoveKind::File));
        let last = Mutex::new(Vec::new());
        let on_change = |_, changes| last.lock().unwrap().extend::<Vec<WatchEvent>>(changes);
        // A folder is reported when it comes, not when what it holds changes.
        std::fs::create_dir(dir.join("ch")).unwrap();
        let ch = |kind| Ok(Event::new(kind).add_path(p.root.join("ch")));
        let came = || ch(EventKind::Create(notify::event::CreateKind::Folder));
        let held = || ch(EventKind::Modify(ModifyKind::Any));
        for (events, shown) in [(vec![came(), held()], 1), (vec![held()], 0)] {
            assert_eq!(
                process_batch(p, &s.own, &s.indexes, &on_change, events),
                shown > 0
            );
            let changes = std::mem::take(&mut *last.lock().unwrap());
            assert_eq!(changes.len(), shown);
            assert!(changes.iter().all(|c| c.change == WatchChange::Create));
        }
        for want in [WatchChange::Modify, WatchChange::Delete] {
            let events = vec![Ok(removed.clone().add_path(p.root.join("a.tex")))];
            process_batch(p, &s.own, &s.indexes, &on_change, events);
            assert_eq!(last.lock().unwrap().pop().unwrap().change, want);
            let _ = std::fs::remove_file(dir.join("a.tex"));
        }
    }

    #[test]
    fn a_watcher_never_reports_hidden_or_outside_paths() {
        let s = &Session::default();
        let (p, dir) = &project("watch-hidden", &[]);
        #[cfg(unix)]
        let (_, outside) = &project("watch-hidden-outside", &[]);
        #[cfg(unix)]
        std::os::unix::fs::symlink(outside, dir.join("link")).unwrap();
        let _watching = s.start(p);
        std::fs::create_dir_all(dir.join(".cache/sub")).unwrap();
        std::fs::write(dir.join(".cache/sub/a.png"), "png").unwrap();
        // Nor one behind a link out of the project.
        #[cfg(unix)]
        std::fs::write(outside.join("private.tex"), "x").unwrap();
        std::fs::write(dir.join("seen.tex"), "x").unwrap();
        // One that never rests does not hold the others back.
        let heard = std::thread::scope(|on| {
            on.spawn(|| {
                let log = dir.join(".cache/log");
                while s.heard.lock().unwrap().is_empty() {
                    std::fs::write(&log, "x").unwrap();
                    std::thread::sleep(Duration::from_millis(50));
                }
            });
            let heard = s.hear(None, "seen.tex");
            s.heard.lock().unwrap().push((None, "seen.tex".to_owned()));
            heard
        });
        assert!(heard.iter().any(|(_, rel)| rel == "seen.tex"), "{heard:?}");
        // The link itself is the project's own; macOS may report it late.
        assert!(
            heard
                .iter()
                .all(|(_, rel)| rel == "seen.tex" || rel == "link"),
            "hidden or outside path in {heard:?}"
        );
    }
}
