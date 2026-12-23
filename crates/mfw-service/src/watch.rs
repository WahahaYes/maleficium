//! Core-owned file watcher: one `notify` thread per session root feeding
//! the index and queuing external-change events for attached adapters.
//!
//! The thread resolves every batch against the session root, re-reads the
//! index entries (`index::touch`), then drops echoes of core's own writes —
//! every core mutating op marks what it left on disk — and queues the rest.
//! Adapters drain the queue: the desktop frontend polls `watch_poll` on a
//! timer, the future HTTP adapter the same way. Each thread also records
//! when it last saw a shown path change, and `flush` processes its pending
//! batch on demand, so a compile start can tell whether a running job is
//! still current (`compile::start`). Processes without a watcher
//! (MCP calls) never go stale either: index reads stat-walk the root unless
//! a watcher keeps it current, so the MCP index stays fresh without the app.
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

use maleficium_events::WatchChange;
use notify::event::{ModifyKind, RenameMode};
use notify::{Config, Event, EventKind, PollWatcher, RecommendedWatcher, Watcher};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ts_rs::TS;

use crate::Core;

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

/// Expected disk state by normalized absolute path.
#[derive(Default)]
pub(crate) struct OwnWrites(Mutex<HashMap<String, Sig>>);

/// The live watcher threads, by session root id.
#[derive(Default)]
pub(crate) struct Watchers(Mutex<HashMap<String, Live>>);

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

/// Queued external changes by session root id, drained by `poll`.
#[derive(Default)]
pub(crate) struct Queues(Mutex<HashMap<String, VecDeque<WatchEvent>>>);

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

/// We wrote `bytes` to `abs`.
pub fn mark_written(cx: &Core, abs: &Path, bytes: &[u8]) {
    own_of(cx)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(key_of(abs), Sig::File(hex(bytes)));
}

/// We removed `abs`.
pub fn mark_removed(cx: &Core, abs: &Path) {
    own_of(cx)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(key_of(abs), Sig::Absent);
}

/// An own change we did not write byte by byte: record what `abs` holds now.
pub fn mark_settled(cx: &Core, abs: &Path) {
    let sig = sig_of(abs);
    own_of(cx)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(key_of(abs), sig);
}

fn own_of(cx: &Core) -> &Mutex<HashMap<String, Sig>> {
    &cx.owns().0
}

/// True while `abs` on disk is still exactly what we left there.
pub fn is_echo(cx: &Core, abs: &Path) -> bool {
    let key = key_of(abs);
    let want = match own_of(cx).lock().map(|o| o.get(&key).cloned()) {
        Ok(Some(w)) => w,
        _ => return false,
    };
    if sig_of(abs) == want {
        return true;
    }
    // A newer own write may have replaced the record meanwhile: keep that one.
    if let Ok(mut o) = own_of(cx).lock()
        && o.get(&key) == Some(&want)
    {
        o.remove(&key);
    }
    false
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
pub fn start(cx: &Core, root_id: &str) -> Result<(), String> {
    start_with_mode(cx, root_id, mode_from_env())
}

fn start_with_mode(cx: &Core, root_id: &str, mode: Mode) -> Result<(), String> {
    let root = super::fs::session_root(cx, root_id)?;
    if !root.is_dir() {
        return Err(format!("project root not a directory: {}", root.display()));
    }
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel::<Msg>();
    {
        let mut live = cx
            .watchers()
            .0
            .lock()
            .map_err(|_| "watcher registry poisoned".to_string())?;
        if live.contains_key(root_id) {
            return Ok(());
        }
        live.insert(
            root_id.to_string(),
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
    if let Err(e) = watcher.watch(&root, notify::RecursiveMode::Recursive) {
        cx.watchers().0.lock().ok().map(|mut l| l.remove(root_id));
        return Err(format!("watch failed for {}: {}", root.display(), e));
    }
    let cx2 = cx.clone();
    let id = root_id.to_string();
    let thread_root = root.clone();
    std::thread::Builder::new()
        .name(format!("maleficium-watch-{root_id}"))
        .spawn(move || run_loop(&cx2, &id, &thread_root, &stop, rx, watcher))
        .map_err(|e| {
            cx.watchers().0.lock().ok().map(|mut l| l.remove(root_id));
            format!("watch failed for {}: {}", root.display(), e)
        })?;
    // The watcher keeps the index current from here on, so reads skip the
    // stat walk until it stops.
    if let Err(e) = super::index::set_watched(cx, root_id, true) {
        eprintln!("index for {root_id} not marked watched, reads keep walking: {e}");
    }
    Ok(())
}

/// Drain the queued external changes for `root_id`.
pub fn poll(cx: &Core, root_id: &str) -> Result<Vec<WatchEvent>, String> {
    super::fs::session_root(cx, root_id)?;
    Ok(cx
        .queues()
        .0
        .lock()
        .map_err(|_| "watch queue poisoned".to_string())?
        .remove(root_id)
        .unwrap_or_default()
        .into())
}

/// Process `root_id`'s pending batch now and return when its watcher last
/// saw a shown path change; `None` when no watcher runs for it (or it did
/// not answer).
pub(crate) fn flush(cx: &Core, root_id: &str) -> Option<SystemTime> {
    let inbox = cx.watchers().0.lock().ok()?.get(root_id)?.inbox.clone();
    let (ack, acked) = mpsc::channel();
    inbox.send(Msg::Flush(ack)).ok()?;
    acked.recv_timeout(Duration::from_secs(2)).ok()
}

/// Stop tracking `root_id`. Idempotent: an untracked root reports success.
pub fn stop(cx: &Core, root_id: &str) -> Result<(), String> {
    if let Ok(mut live) = cx.watchers().0.lock() {
        // The flag outlives the registry entry: the thread exits on its
        // next tick even though no new batch will ever queue for this root.
        if let Some(w) = live.remove(root_id) {
            w.stop.store(true, Ordering::Relaxed);
        }
    }
    super::index::set_watched(cx, root_id, false)
}

fn run_loop(
    cx: &Core,
    root_id: &str,
    root: &Path,
    stop: &AtomicBool,
    rx: mpsc::Receiver<Msg>,
    _watcher: Box<dyn notify::Watcher + Send>,
) {
    let mut pending: Vec<Event> = Vec::new();
    let mut last = std::time::Instant::now();
    let mut last_change = SystemTime::now();
    let mut process = |pending: &mut Vec<Event>| {
        if process_batch(cx, root_id, root, std::mem::take(pending)) {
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
fn process_batch(cx: &Core, root_id: &str, root: &Path, events: Vec<Event>) -> bool {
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
            let mut rels = ev
                .paths
                .iter()
                .filter_map(|p| crate::index::rel_of(root, p));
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
        for rel in ev
            .paths
            .iter()
            .filter_map(|p| crate::index::rel_of(root, p))
        {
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
        .any(|rel| !rel.split('/').any(crate::is_hidden_name));
    // Every change, own writes included, is what the disk now holds.
    let abs: Vec<String> = order
        .iter()
        .map(|rel| root.join(rel).to_string_lossy().into_owned())
        .collect();
    if let Err(e) = super::index::touch(cx, root_id, &abs) {
        eprintln!("index for {root_id} missed {} changes: {e}", abs.len());
    }
    let Ok(mut queued) = cx.queues().0.lock() else {
        return shown;
    };
    let queue = queued.entry(root_id.to_string()).or_default();
    for rel in order {
        let Some(change) = kinds.remove(&rel) else {
            continue;
        };
        // Echoes of our own writes: the disk still holds what we wrote.
        if is_echo(cx, &root.join(&rel)) {
            continue;
        }
        // Hidden paths (build outputs, version control) are never shown, so a
        // change there is nothing to react to.
        if rel.split('/').any(crate::is_hidden_name) {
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
    use std::path::PathBuf;
    use typed_path::Utf8UnixPath;

    fn grant_tmp(cx: &Core, name: &str) -> (String, PathBuf) {
        let dir = mfw_project::test_scratch::dir(&format!("watch-{}", name));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let canon = dunce::canonicalize(&dir).unwrap();
        let id = format!("w-{}", name);
        super::super::grant_root(cx, &id, &canon.to_string_lossy()).unwrap();
        (id, canon)
    }

    /// Drain `poll` until `want` appears or the budget runs out (watcher
    /// threads and OS event delivery are timing, not logic).
    fn poll_until(cx: &Core, id: &str, want: &str, tries: u32) -> Vec<WatchEvent> {
        for _ in 0..tries {
            let got = poll(cx, id).unwrap();
            if got.iter().any(|e| e.rel == want) {
                return got;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        poll(cx, id).unwrap()
    }

    #[test]
    fn an_echo_is_a_recorded_write_removal_or_settle_and_nothing_else() {
        let cx = &Core::default();
        let (_id, dir) = grant_tmp(cx, "echo");
        let abs = dir.join("a.tex");
        // A save's echoes are suppressed however many arrive.
        std::fs::write(&abs, "mine").unwrap();
        mark_written(cx, &abs, b"mine");
        assert!(is_echo(cx, &abs));
        assert!(is_echo(cx, &abs));
        // An external edit right after it is reported, and the record is
        // gone: later events on this path are external too.
        std::fs::write(&abs, "theirs").unwrap();
        assert!(!is_echo(cx, &abs));
        std::fs::write(&abs, "mine").unwrap();
        assert!(!is_echo(cx, &abs));
        // An unrecorded path is never an echo.
        std::fs::write(dir.join("b.tex"), "x").unwrap();
        assert!(!is_echo(cx, &dir.join("b.tex")));
        // A removal matches an absent path only.
        let old = dir.join("old.tex");
        mark_removed(cx, &old);
        assert!(is_echo(cx, &old));
        std::fs::write(&old, "recreated elsewhere").unwrap();
        assert!(!is_echo(cx, &old));
        // A settled path is recorded from what the disk holds.
        std::fs::write(dir.join("new.tex"), "moved content").unwrap();
        mark_settled(cx, &dir.join("new.tex"));
        assert!(is_echo(cx, &dir.join("new.tex")));
    }

    #[test]
    fn save_marks_its_own_write() {
        let cx = &Core::default();
        let (id, _dir) = grant_tmp(cx, "save-marks");
        super::super::save(cx, &id, Utf8UnixPath::new("a.tex"), b"hello", None).unwrap();
        let root = super::super::session_root(cx, &id).unwrap();
        assert!(is_echo(cx, &root.join("a.tex")));
        std::fs::write(root.join("a.tex"), "theirs").unwrap();
        assert!(!is_echo(cx, &root.join("a.tex")));
    }

    #[test]
    fn watcher_queues_external_writes_and_feeds_the_index() {
        let cx = &Core::default();
        let (id, dir) = grant_tmp(cx, "live");
        start_with_mode(cx, &id, Mode::Recommended).unwrap();
        // Idempotent: a second start neither errors nor duplicates.
        start_with_mode(cx, &id, Mode::Recommended).unwrap();
        std::fs::write(dir.join("a.tex"), "one").unwrap();
        let got = poll_until(cx, &id, "a.tex", 25);
        assert!(
            got.iter().any(|e| e.rel == "a.tex"),
            "no event for a.tex in {got:?}"
        );
        super::super::index::with(cx, &id, |l| {
            assert_eq!(l.index.get("a.tex").unwrap().text, Some("one"));
        })
        .unwrap();
        stop(cx, &id).unwrap();
        // Idempotent stop.
        stop(cx, &id).unwrap();
    }

    #[test]
    fn watcher_never_queues_hidden_or_outside_paths() {
        let cx = &Core::default();
        let (id, dir) = grant_tmp(cx, "hidden");
        #[cfg(unix)]
        let (_, outside) = grant_tmp(cx, "hidden-outside");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, dir.join("link")).unwrap();
        start_with_mode(cx, &id, Mode::Recommended).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        std::fs::create_dir_all(dir.join(".cache/sub")).unwrap();
        std::fs::write(dir.join(".cache/sub/a.png"), "png").unwrap();
        // Nor one behind a link out of the project.
        #[cfg(unix)]
        std::fs::write(outside.join("private.tex"), "x").unwrap();
        std::fs::write(dir.join("seen.tex"), "x").unwrap();
        let mut got = Vec::new();
        for _ in 0..25 {
            got.extend(poll(cx, &id).unwrap());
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
        stop(cx, &id).unwrap();
    }

    #[test]
    fn watcher_hides_own_saves_but_keeps_the_index_current() {
        let cx = &Core::default();
        let (id, dir) = grant_tmp(cx, "own");
        start_with_mode(cx, &id, Mode::Recommended).unwrap();
        // Let the watcher thread build its watch before the save lands.
        std::thread::sleep(Duration::from_millis(500));
        super::super::save(cx, &id, Utf8UnixPath::new("b.tex"), b"mine", None).unwrap();
        super::super::save(
            cx,
            &id,
            Utf8UnixPath::new("b.tex"),
            b"mine 2",
            Some(b"mine"),
        )
        .unwrap();
        // Drain for longer than the batch window: an echo would arrive here.
        std::thread::sleep(Duration::from_millis(1200));
        let got = poll(cx, &id).unwrap();
        assert!(got.is_empty(), "own save queued in {got:?}");
        // ... while the index still learned what the disk now holds.
        super::super::index::with(cx, &id, |l| {
            assert_eq!(l.index.get("b.tex").unwrap().text, Some("mine 2"));
        })
        .unwrap();
        stop(cx, &id).unwrap();
        let _ = dir;
    }

    #[test]
    fn poll_mode_watches_without_the_os_backend() {
        let cx = &Core::default();
        let (id, dir) = grant_tmp(cx, "pollmode");
        start_with_mode(cx, &id, Mode::Poll(Duration::from_millis(100))).unwrap();
        std::fs::write(dir.join("p.tex"), "polled").unwrap();
        let got = poll_until(cx, &id, "p.tex", 30);
        assert!(
            got.iter().any(|e| e.rel == "p.tex"),
            "no event for p.tex in {got:?}"
        );
        stop(cx, &id).unwrap();
    }

    #[test]
    fn poll_interval_comes_from_the_environment() {
        assert!(matches!(mode_from_env(), Mode::Recommended));
    }

    #[test]
    fn start_rejects_unknown_roots() {
        let cx = &Core::default();
        assert!(start(cx, "no-such-root").is_err());
        assert!(poll(cx, "no-such-root").is_err());
    }
}
