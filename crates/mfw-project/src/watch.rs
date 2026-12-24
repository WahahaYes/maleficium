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

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::time::{Duration, SystemTime};
use typed_path::Utf8UnixPathBuf;

use notify::event::{ModifyKind, RenameMode};
use notify::{Config, Event, EventKind, RecommendedWatcher, Watcher};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ts_rs::TS;

use crate::live::{self, Indexes};
use crate::{Project, guard};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, TS)]
#[serde(rename_all = "lowercase")]
pub enum WatchChange {
    Create,
    Modify,
    Delete,
}

/// One change: the root-relative path and what happened to it.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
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
    left: Arc<Mutex<HashMap<String, (Sig, u64)>>>,
    client: u64,
}

/// A project's running watcher thread, which stops when this is dropped.
pub struct Watching(mpsc::Sender<Msg>);

/// What a watcher thread receives: a raw event, a flush to answer, once its
/// pending batch is processed, with when it last saw a shown path change (its
/// start, before any), or the end.
enum Msg {
    Event(Result<Event, notify::Error>),
    Flush(mpsc::Sender<SystemTime>),
    Stop,
}

/// Batches settle this long after the last raw event before processing.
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
            left: self.left.clone(),
            client,
        }
    }

    fn left(&self) -> MutexGuard<'_, HashMap<String, (Sig, u64)>> {
        self.left.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn mark(&self, abs: &Path, sig: Sig) {
        self.left().insert(key_of(abs), (sig, self.client));
    }

    /// We wrote `bytes` to `abs`.
    pub fn mark_written(&self, abs: &Path, bytes: &[u8]) {
        self.mark(abs, Sig::File(hex(bytes)));
    }

    /// We removed `abs`.
    pub(crate) fn mark_removed(&self, abs: &Path) {
        self.mark(abs, Sig::Absent);
    }

    /// An own change we did not write byte by byte: record what `abs` holds now.
    pub(crate) fn mark_settled(&self, abs: &Path) {
        self.mark(abs, sig_of(abs));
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
        let want = self.left().get(&key).cloned()?;
        if sig_of(abs) == want.0 {
            return Some(want.1);
        }
        // A newer own write may have replaced the record meanwhile: keep that one.
        let mut left = self.left();
        if left.get(&key) == Some(&want) {
            left.remove(&key);
        }
        None
    }
}

/// Watch the project: a thread feeds the index and calls `on_change` with
/// each batch's changes, once for each client that wrote some of them and once
/// for those from outside (`None`).
pub fn start(
    p: &Project,
    own: &OwnWrites,
    indexes: &Indexes,
    on_change: impl Fn(Option<u64>, Vec<WatchEvent>) + Send + 'static,
) -> Result<Watching, String> {
    let (root_id, root) = (p.id, &p.root);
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
    let config = Config::default().with_follow_symlinks(false);
    let mut watcher = RecommendedWatcher::new(tx, config).map_err(|e| failed(&e))?;
    watcher
        .watch(root, notify::RecursiveMode::Recursive)
        .map_err(|e| failed(&e))?;
    let started = SystemTime::now();
    let (thread_root, dirs) = (root.clone(), p.dirs.clone());
    let (own, thread_indexes) = (own.clone(), indexes.clone());
    std::thread::Builder::new()
        .name(format!("maleficium-watch-{root_id}"))
        .spawn(move || {
            let p = Project {
                id: root_id,
                root: thread_root,
                dirs: &dirs,
            };
            let batch = |events| process_batch(&p, &own, &thread_indexes, &on_change, events);
            run_loop(batch, started, rx, watcher)
        })
        .map_err(|e| failed(&e))?;
    // The watcher keeps the index current from here on, so reads skip the
    // stat walk.
    if let Err(e) = live::set_watched(indexes, root_id) {
        eprintln!("index for {root_id} not marked watched, reads keep walking: {e}");
    }
    Ok(Watching(inbox))
}

impl Watching {
    /// Process the pending batch now and return when the watcher last saw a
    /// shown path change; `None` when it did not answer.
    pub fn flush(&self) -> Option<SystemTime> {
        let (ack, acked) = mpsc::channel();
        self.0.send(Msg::Flush(ack)).ok()?;
        acked.recv_timeout(Duration::from_secs(2)).ok()
    }
}

impl Drop for Watching {
    fn drop(&mut self) {
        // necro-allow rust/swallowed-error: a thread that already left needs no stop
        let _ = self.0.send(Msg::Stop);
    }
}

/// Collects events until they settle, then gives them to `batch`, which says
/// whether a shown path changed.
fn run_loop(
    batch: impl Fn(Vec<Event>) -> bool,
    started: SystemTime,
    rx: mpsc::Receiver<Msg>,
    _watcher: RecommendedWatcher,
) {
    let mut pending: Vec<Event> = Vec::new();
    let mut last = std::time::Instant::now();
    let mut last_change = started;
    let mut process = |pending: &mut Vec<Event>| {
        if batch(std::mem::take(pending)) {
            last_change = SystemTime::now();
        }
        last_change
    };
    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(Msg::Event(Ok(ev))) => {
                pending.push(ev);
                last = std::time::Instant::now();
            }
            Ok(Msg::Event(Err(_))) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Ok(Msg::Flush(ack)) => {
                // necro-allow rust/swallowed-error: a flush that gave up waiting has no one to tell
                let _ = ack.send(process(&mut pending));
            }
            Ok(Msg::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if !pending.is_empty() && last.elapsed() >= Duration::from_millis(DEBOUNCE_MS) {
            process(&mut pending);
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

/// Apply one batch; true when it changed a shown path.
fn process_batch(
    p: &Project,
    own: &OwnWrites,
    indexes: &Indexes,
    on_change: &impl Fn(Option<u64>, Vec<WatchEvent>),
    events: Vec<Event>,
) -> bool {
    let (root_id, root) = (p.id, &p.root);
    // Collapse the burst to the latest change per path (order: first seen).
    let mut order: Vec<String> = Vec::new();
    let mut kinds: HashMap<String, WatchChange> = HashMap::new();
    let mut note = |rel: String, change: WatchChange| {
        if !kinds.contains_key(&rel) {
            order.push(rel.clone());
        }
        kinds.insert(rel, change);
    };
    for ev in &events {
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
        for rel in ev.paths.iter().filter_map(|p| live::rel_of(root, p)) {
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
    if order.is_empty() {
        return false;
    }
    // Every change, hidden ones included, is what the disk now holds.
    let abs: Vec<String> = order
        .iter()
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
            let changes = by_writer.entry(own.writer(&root.join(&rel))).or_default();
            let rel = Utf8UnixPathBuf::from(rel);
            changes.push(WatchEvent { rel, change });
        }
    }
    for (writer, changes) in by_writer {
        on_change(writer, changes);
    }
    shown
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_scratch::project;
    use typed_path::Utf8UnixPath;

    /// Who changed which file.
    type Heard = Vec<(Option<u64>, String)>;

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
            let on_change = move |by, changes: Vec<WatchEvent>| {
                let changes = changes.into_iter().map(|c| (by, c.rel.to_string()));
                heard.lock().unwrap().extend(changes);
            };
            start(p, &self.own, &self.indexes, on_change).unwrap()
        }

        /// Everything heard, once `want` is among it or the budget runs out
        /// (watcher threads and OS event delivery are timing, not logic).
        fn hear(&self, want: &str) -> Heard {
            for _ in 0..50 {
                if self
                    .heard
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|(_, rel)| rel == want)
                {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            self.heard.lock().unwrap().clone()
        }

        fn save(&self, p: &Project, by: u64, rel: &str, text: &[u8], base: Option<&[u8]>) {
            crate::fs::save(p, &self.own.by(by), Utf8UnixPath::new(rel), text, base).unwrap();
        }

        fn is_echo(&self, abs: &Path) -> bool {
            self.own.writer(abs).is_some()
        }

        fn assert_indexed(&self, p: &Project, rel: &str, text: &str) {
            live::with(p, &self.indexes, |l| {
                assert_eq!(l.index.get(rel).unwrap().text, Some(text));
            })
            .unwrap();
        }
    }

    #[test]
    fn an_echo_is_a_recorded_write_removal_or_settle_and_nothing_else() {
        let s = &Session::default();
        let (p, dir) = &project("watch-echo", &[]);
        let abs = dir.join("a.tex");
        // A save's echoes are suppressed however many arrive.
        std::fs::write(&abs, "mine").unwrap();
        s.own.mark_written(&abs, b"mine");
        assert!(s.is_echo(&abs));
        assert!(s.is_echo(&abs));
        // An external edit right after it is reported, and the record is
        // gone: later events on this path are external too.
        std::fs::write(&abs, "theirs").unwrap();
        assert!(!s.is_echo(&abs));
        std::fs::write(&abs, "mine").unwrap();
        assert!(!s.is_echo(&abs));
        // An unrecorded path is never an echo.
        std::fs::write(dir.join("b.tex"), "x").unwrap();
        assert!(!s.is_echo(&dir.join("b.tex")));
        // A removal matches an absent path only.
        let old = dir.join("old.tex");
        s.own.mark_removed(&old);
        assert!(s.is_echo(&old));
        std::fs::write(&old, "recreated elsewhere").unwrap();
        assert!(!s.is_echo(&old));
        // A settled path is recorded from what the disk holds.
        std::fs::write(dir.join("new.tex"), "moved content").unwrap();
        s.own.mark_settled(&dir.join("new.tex"));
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
    /// client left, else as from outside, and the index learns them all.
    #[test]
    fn a_watcher_reports_each_change_with_its_writer_and_feeds_the_index() {
        let s = &Session::default();
        let (p, dir) = &project("watch-live", &[]);
        let _watching = s.start(p);
        s.save(p, 7, "a.tex", b"mine", None);
        s.save(p, 7, "a.tex", b"mine 2", Some(b"mine"));
        let mut heard = s.hear("a.tex");
        heard.dedup();
        assert_eq!(heard, [(Some(7), "a.tex".to_owned())]);
        s.assert_indexed(p, "a.tex", "mine 2");
        s.heard.lock().unwrap().clear();
        s.save(p, 8, "b.tex", b"eight's", None);
        std::fs::write(dir.join("a.tex"), "theirs").unwrap();
        s.hear("a.tex");
        let mut heard = s.hear("b.tex");
        heard.sort();
        heard.dedup();
        let want = [(None, "a.tex".to_owned()), (Some(8), "b.tex".to_owned())];
        assert_eq!(heard, want);
        s.assert_indexed(p, "a.tex", "theirs");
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
        let heard = s.hear("seen.tex");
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
