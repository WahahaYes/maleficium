//! The file watcher: one `notify` thread per project, which feeds the index
//! and queues external changes for whoever polls.
//!
//! The thread resolves every batch against the project's root, re-reads the
//! index entries (`live::touch`), then drops the echoes of our own
//! writes ([`OwnWrites`]: every change made here marks what it left on disk)
//! and queues the rest for [`poll`]. Each thread also records when it last saw
//! a shown path change, and [`flush`] processes its pending batch on demand,
//! so a caller can tell whether anything changed since a given time. Without a
//! watcher the index does not go stale either: its reads stat-walk the root.
//!
//! Docker bind mounts (xp.2 risk): inotify does not cross Docker Desktop's
//! file-sharing boundary, so a watcher inside the container misses host
//! writes. `MALEFICIUM_WATCH_POLL_MS` switches this module to a polling
//! watcher with that interval; unset, the OS watcher runs. Either way the
//! stat walk behind unwatched reads and the frontend's focus recheck stay
//! the backstop: a missed event costs freshness, never correctness.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::{Duration, SystemTime};
use typed_path::Utf8UnixPathBuf;

use notify::event::{ModifyKind, RenameMode};
use notify::{Config, Event, EventKind, PollWatcher, RecommendedWatcher, Watcher};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ts_rs::TS;

use crate::live::{self, Indexes};
use crate::{Project, RootId, guard};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, TS)]
#[serde(rename_all = "lowercase")]
pub enum WatchChange {
    Create,
    Modify,
    Delete,
}

/// One queued change: the root-relative path and what happened to it.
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

/// Expected disk state by normalized absolute path. Clones share it.
#[derive(Clone, Default)]
pub struct OwnWrites(Arc<Mutex<HashMap<String, Sig>>>);

/// The live watcher threads, by project id.
#[derive(Default)]
pub struct Watchers(Mutex<HashMap<RootId, Live>>);

/// One root's watcher thread: its stop flag and its inbox.
struct Live {
    stop: Arc<AtomicBool>,
    inbox: mpsc::Sender<Msg>,
}

/// What a watcher thread receives: a raw event, or a flush to answer, once
/// its pending batch is processed, with when it last saw a shown path
/// change (its start, before any).
enum Msg {
    Event(Result<Event, notify::Error>),
    Flush(mpsc::Sender<SystemTime>),
}

/// Queued external changes by project id, drained by `poll`. Clones share
/// them.
#[derive(Clone, Default)]
pub struct Queues(Arc<Mutex<HashMap<RootId, VecDeque<WatchEvent>>>>);

/// Batches settle this long after the last raw event before processing.
const DEBOUNCE_MS: u64 = 250;
/// Queued changes kept per root; overflow drops the oldest (a stat walk on
/// the next read still converges the index, so nothing is lost but latency).
const MAX_QUEUED: usize = 2000;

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
    /// We wrote `bytes` to `abs`.
    pub fn mark_written(&self, abs: &Path, bytes: &[u8]) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key_of(abs), Sig::File(hex(bytes)));
    }

    /// We removed `abs`.
    pub(crate) fn mark_removed(&self, abs: &Path) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key_of(abs), Sig::Absent);
    }

    /// An own change we did not write byte by byte: record what `abs` holds now.
    pub(crate) fn mark_settled(&self, abs: &Path) {
        let sig = sig_of(abs);
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key_of(abs), sig);
    }

    /// True while `abs` on disk is still exactly what we left there. Where the
    /// disk ignores letter case, a name from before a rename still opens the
    /// file, so what we left under the name it has now counts too.
    fn is_echo(&self, abs: &Path) -> bool {
        self.holds(abs)
            || (!abs.is_symlink()
                && guard::canonicalize(abs).is_ok_and(|own| own != abs && self.holds(&own)))
    }

    /// True while `abs` holds what we last left under that very name; drops
    /// the record when it does not.
    fn holds(&self, abs: &Path) -> bool {
        let key = key_of(abs);
        let want = match self.0.lock().map(|o| o.get(&key).cloned()) {
            Ok(Some(w)) => w,
            _ => return false,
        };
        if sig_of(abs) == want {
            return true;
        }
        // A newer own write may have replaced the record meanwhile: keep that one.
        if let Ok(mut o) = self.0.lock()
            && o.get(&key) == Some(&want)
        {
            o.remove(&key);
        }
        false
    }
}

/// Which watcher implementation a root gets.
#[derive(Debug, Clone, Copy)]
enum Mode {
    Recommended,
    Poll(Duration),
}

fn mode_from_env() -> Mode {
    match std::env::var("MALEFICIUM_WATCH_POLL_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|ms| *ms > 0)
    {
        Some(ms) => Mode::Poll(Duration::from_millis(ms)),
        None => Mode::Recommended,
    }
}

/// Start tracking `root_id`: a watcher thread feeds the index and queues
/// external changes. Idempotent: a live root reports success.
pub fn start(
    p: &Project,
    watchers: &Watchers,
    queues: &Queues,
    own: &OwnWrites,
    indexes: &Indexes,
) -> Result<(), String> {
    start_with_mode(p, watchers, queues, own, indexes, mode_from_env())
}

fn start_with_mode(
    p: &Project,
    watchers: &Watchers,
    queues: &Queues,
    own: &OwnWrites,
    indexes: &Indexes,
    mode: Mode,
) -> Result<(), String> {
    let (root_id, root) = (p.id, &p.root);
    if !root.is_dir() {
        return Err(format!("project root not a directory: {}", root.display()));
    }
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel::<Msg>();
    {
        let mut live = watchers
            .0
            .lock()
            .map_err(|_| "watcher registry poisoned".to_string())?;
        if live.contains_key(&root_id) {
            return Ok(());
        }
        live.insert(
            root_id,
            Live {
                stop: stop.clone(),
                inbox: tx.clone(),
            },
        );
    }
    let tx = move |e: Result<Event, notify::Error>| {
        // necro-allow rust/swallowed-error: the thread left (stopped), so nobody wants the event
        let _ = tx.send(Msg::Event(e));
    };
    // Build on this thread: a construction failure (fd exhaustion for
    // inotify) reports to the caller instead of dying silently inside one.
    // A link may lead out of the project: only its own changes count.
    let config = Config::default().with_follow_symlinks(false);
    let mut watcher: Box<dyn notify::Watcher + Send> = match mode {
        Mode::Recommended => Box::new(
            RecommendedWatcher::new(tx, config)
                .map_err(|e| format!("watch failed for {}: {}", root.display(), e))?,
        ),
        Mode::Poll(interval) => Box::new(
            PollWatcher::new(tx, config.with_poll_interval(interval))
                .map_err(|e| format!("watch failed for {}: {}", root.display(), e))?,
        ),
    };
    if let Err(e) = watcher.watch(root, notify::RecursiveMode::Recursive) {
        watchers.0.lock().ok().map(|mut l| l.remove(&root_id));
        return Err(format!("watch failed for {}: {}", root.display(), e));
    }
    let (thread_root, dirs) = (root.clone(), p.dirs.clone());
    let (queues, own, thread_indexes) = (queues.clone(), own.clone(), indexes.clone());
    std::thread::Builder::new()
        .name(format!("maleficium-watch-{root_id}"))
        .spawn(move || {
            let p = Project {
                id: root_id,
                root: thread_root,
                dirs: &dirs,
            };
            run_loop(&p, &queues, &own, &thread_indexes, &stop, rx, watcher)
        })
        .map_err(|e| {
            watchers.0.lock().ok().map(|mut l| l.remove(&root_id));
            format!("watch failed for {}: {}", root.display(), e)
        })?;
    // The watcher keeps the index current from here on, so reads skip the
    // stat walk until it stops.
    if let Err(e) = live::set_watched(indexes, root_id, true) {
        eprintln!("index for {root_id} not marked watched, reads keep walking: {e}");
    }
    Ok(())
}

/// Drain the queued external changes of the project.
pub fn poll(p: &Project, queues: &Queues) -> Result<Vec<WatchEvent>, String> {
    Ok(queues
        .0
        .lock()
        .map_err(|_| "watch queue poisoned".to_string())?
        .remove(&p.id)
        .unwrap_or_default()
        .into())
}

/// Process `root_id`'s pending batch now and return when its watcher last
/// saw a shown path change; `None` when no watcher runs for it (or it did
/// not answer).
pub fn flush(watchers: &Watchers, root_id: RootId) -> Option<SystemTime> {
    let inbox = watchers.0.lock().ok()?.get(&root_id)?.inbox.clone();
    let (ack, acked) = mpsc::channel();
    inbox.send(Msg::Flush(ack)).ok()?;
    acked.recv_timeout(Duration::from_secs(2)).ok()
}

/// Stop tracking `root_id`. Idempotent: an untracked root reports success.
pub fn stop(watchers: &Watchers, indexes: &Indexes, root_id: RootId) -> Result<(), String> {
    if let Ok(mut live) = watchers.0.lock() {
        // The flag outlives the registry entry: the thread exits on its
        // next tick even though no new batch will ever queue for this root.
        if let Some(w) = live.remove(&root_id) {
            w.stop.store(true, Ordering::Relaxed);
        }
    }
    live::set_watched(indexes, root_id, false)
}

fn run_loop(
    p: &Project,
    queues: &Queues,
    own: &OwnWrites,
    indexes: &Indexes,
    stop: &AtomicBool,
    rx: mpsc::Receiver<Msg>,
    _watcher: Box<dyn notify::Watcher + Send>,
) {
    let mut pending: Vec<Event> = Vec::new();
    let mut last = std::time::Instant::now();
    let mut last_change = SystemTime::now();
    let mut process = |pending: &mut Vec<Event>| {
        if process_batch(p, queues, own, indexes, std::mem::take(pending)) {
            last_change = SystemTime::now();
        }
        last_change
    };
    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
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
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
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
    queues: &Queues,
    own: &OwnWrites,
    indexes: &Indexes,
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
    let shown = order
        .iter()
        .any(|rel| !rel.split('/').any(crate::fs::is_hidden_name));
    // Every change, own writes included, is what the disk now holds.
    let abs: Vec<String> = order
        .iter()
        .map(|rel| root.join(rel).to_string_lossy().into_owned())
        .collect();
    if let Err(e) = live::touch(p, indexes, &abs) {
        eprintln!("index for {root_id} missed {} changes: {e}", abs.len());
    }
    let Ok(mut queued) = queues.0.lock() else {
        return shown;
    };
    let queue = queued.entry(root_id).or_default();
    for rel in order {
        let Some(change) = kinds.remove(&rel) else {
            continue;
        };
        // Echoes of our own writes: the disk still holds what we wrote.
        if own.is_echo(&root.join(&rel)) {
            continue;
        }
        // Hidden paths (build outputs, version control) are never shown, so a
        // change there is nothing to react to.
        if rel.split('/').any(crate::fs::is_hidden_name) {
            continue;
        }
        queue.push_back(WatchEvent {
            rel: Utf8UnixPathBuf::from(rel),
            change,
        });
        while queue.len() > MAX_QUEUED {
            queue.pop_front();
        }
    }
    shown
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_scratch::project;
    use typed_path::Utf8UnixPath;

    /// The registries of one session.
    #[derive(Default)]
    struct Session {
        watchers: Watchers,
        queues: Queues,
        own: OwnWrites,
        indexes: Indexes,
    }

    impl Session {
        fn start(&self, p: &Project, mode: Mode) {
            let (watchers, queues) = (&self.watchers, &self.queues);
            start_with_mode(p, watchers, queues, &self.own, &self.indexes, mode).unwrap();
        }

        fn poll(&self, p: &Project) -> Vec<WatchEvent> {
            poll(p, &self.queues).unwrap()
        }

        fn save(&self, p: &Project, rel: &str, text: &[u8], base: Option<&[u8]>) {
            crate::fs::save(p, &self.own, Utf8UnixPath::new(rel), text, base).unwrap();
        }

        fn stop(&self, p: &Project) {
            stop(&self.watchers, &self.indexes, p.id).unwrap();
        }

        fn assert_indexed(&self, p: &Project, rel: &str, text: &str) {
            live::with(p, &self.indexes, |l| {
                assert_eq!(l.index.get(rel).unwrap().text, Some(text));
            })
            .unwrap();
        }
    }

    /// Drain `poll` until `want` appears or the budget runs out (watcher
    /// threads and OS event delivery are timing, not logic).
    fn poll_until(s: &Session, p: &Project, want: &str, tries: u32) -> Vec<WatchEvent> {
        for _ in 0..tries {
            let got = s.poll(p);
            if got.iter().any(|e| e.rel == want) {
                return got;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        s.poll(p)
    }

    #[test]
    fn an_echo_is_a_recorded_write_removal_or_settle_and_nothing_else() {
        let s = &Session::default();
        let (p, dir) = &project("watch-echo", &[]);
        let abs = dir.join("a.tex");
        // A save's echoes are suppressed however many arrive.
        std::fs::write(&abs, "mine").unwrap();
        s.own.mark_written(&abs, b"mine");
        assert!(s.own.is_echo(&abs));
        assert!(s.own.is_echo(&abs));
        // An external edit right after it is reported, and the record is
        // gone: later events on this path are external too.
        std::fs::write(&abs, "theirs").unwrap();
        assert!(!s.own.is_echo(&abs));
        std::fs::write(&abs, "mine").unwrap();
        assert!(!s.own.is_echo(&abs));
        // An unrecorded path is never an echo.
        std::fs::write(dir.join("b.tex"), "x").unwrap();
        assert!(!s.own.is_echo(&dir.join("b.tex")));
        // A removal matches an absent path only.
        let old = dir.join("old.tex");
        s.own.mark_removed(&old);
        assert!(s.own.is_echo(&old));
        std::fs::write(&old, "recreated elsewhere").unwrap();
        assert!(!s.own.is_echo(&old));
        // A settled path is recorded from what the disk holds.
        std::fs::write(dir.join("new.tex"), "moved content").unwrap();
        s.own.mark_settled(&dir.join("new.tex"));
        assert!(s.own.is_echo(&dir.join("new.tex")));
        // A rename that only changes letter case is an echo under both names,
        // though the old one may still open the file. An edit after it is not.
        let [from, to] = ["new.tex", "New.tex"].map(Utf8UnixPath::new);
        crate::fs::rename_path(p, &s.own, from, to).unwrap();
        for name in [from, to, from] {
            assert!(s.own.is_echo(&dir.join(name.as_str())), "{name}");
        }
        std::fs::write(dir.join("New.tex"), "theirs").unwrap();
        for name in [from, to] {
            let gone = !dir.join(name.as_str()).exists();
            assert_eq!(s.own.is_echo(&dir.join(name.as_str())), gone, "{name}");
        }
    }

    #[test]
    fn save_marks_its_own_write() {
        let s = &Session::default();
        let (p, dir) = &project("watch-save-marks", &[]);
        s.save(p, "a.tex", b"hello", None);
        assert!(s.own.is_echo(&dir.join("a.tex")));
        std::fs::write(dir.join("a.tex"), "theirs").unwrap();
        assert!(!s.own.is_echo(&dir.join("a.tex")));
    }

    #[test]
    fn watcher_queues_external_writes_and_feeds_the_index() {
        let s = &Session::default();
        let (p, dir) = &project("watch-live", &[]);
        s.start(p, Mode::Recommended);
        // Idempotent: a second start neither errors nor duplicates.
        s.start(p, Mode::Recommended);
        std::fs::write(dir.join("a.tex"), "one").unwrap();
        let got = poll_until(s, p, "a.tex", 25);
        assert!(
            got.iter().any(|e| e.rel == "a.tex"),
            "no event for a.tex in {got:?}"
        );
        s.assert_indexed(p, "a.tex", "one");
        s.stop(p);
        // Idempotent stop.
        s.stop(p);
    }

    #[test]
    fn watcher_never_queues_hidden_or_outside_paths() {
        let s = &Session::default();
        let (p, dir) = &project("watch-hidden", &[]);
        #[cfg(unix)]
        let (_, outside) = &project("watch-hidden-outside", &[]);
        #[cfg(unix)]
        std::os::unix::fs::symlink(outside, dir.join("link")).unwrap();
        s.start(p, Mode::Recommended);
        std::thread::sleep(Duration::from_millis(500));
        std::fs::create_dir_all(dir.join(".cache/sub")).unwrap();
        std::fs::write(dir.join(".cache/sub/a.png"), "png").unwrap();
        // Nor one behind a link out of the project.
        #[cfg(unix)]
        std::fs::write(outside.join("private.tex"), "x").unwrap();
        std::fs::write(dir.join("seen.tex"), "x").unwrap();
        let mut got = Vec::new();
        for _ in 0..25 {
            got.extend(s.poll(p));
            if got.iter().any(|e| e.rel == "seen.tex") {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        assert!(got.iter().any(|e| e.rel == "seen.tex"), "{got:?}");
        // The link itself is the project's own; macOS may report it late.
        assert!(
            got.iter().all(|e| e.rel == "seen.tex" || e.rel == "link"),
            "hidden or outside path queued in {got:?}"
        );
        s.stop(p);
    }

    #[test]
    fn watcher_hides_own_saves_but_keeps_the_index_current() {
        let s = &Session::default();
        let (p, _) = &project("watch-own", &[]);
        s.start(p, Mode::Recommended);
        // Let the watcher thread build its watch before the save lands.
        std::thread::sleep(Duration::from_millis(500));
        s.save(p, "b.tex", b"mine", None);
        s.save(p, "b.tex", b"mine 2", Some(b"mine"));
        // Drain for longer than the batch window: an echo would arrive here.
        std::thread::sleep(Duration::from_millis(1200));
        let got = s.poll(p);
        assert!(got.is_empty(), "own save queued in {got:?}");
        // ... while the index still learned what the disk now holds.
        s.assert_indexed(p, "b.tex", "mine 2");
        s.stop(p);
    }

    #[test]
    fn poll_mode_watches_without_the_os_backend() {
        let s = &Session::default();
        let (p, dir) = &project("watch-pollmode", &[]);
        s.start(p, Mode::Poll(Duration::from_millis(100)));
        std::fs::write(dir.join("p.tex"), "polled").unwrap();
        let got = poll_until(s, p, "p.tex", 30);
        assert!(
            got.iter().any(|e| e.rel == "p.tex"),
            "no event for p.tex in {got:?}"
        );
        s.stop(p);
    }

    #[test]
    fn poll_interval_comes_from_the_environment() {
        assert!(matches!(mode_from_env(), Mode::Recommended));
    }
}
