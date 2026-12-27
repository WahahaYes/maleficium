//! The session: what it is, the projects it has open, and the events the
//! service pushes to its subscribers as they happen.

use crate::compile::JobInfo;
use crate::log::{FileOp, Log, LogEntry, LogKind, SessionWhat};
use crate::{Actor, ClientKind, Service};
use mfw_project::fs::rel_to;
use mfw_project::mainfile::{self, MainResolution};
use mfw_project::outputs::{MainOutputs, OutputStamp, output_stamp};
use mfw_project::proc::Identity;
use mfw_project::tex::{self, TexInstall};
use mfw_project::watch::{self, WatchEvent, Watching};
use mfw_project::{Project, RootId, live, unsaved};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use ts_rs::TS;
use typed_path::{Utf8UnixPath, Utf8UnixPathBuf};

/// An open project: the id the other operations take, its canonical path and
/// its main file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ProjectInfo {
    pub root_id: RootId,
    pub path: String,
    pub main: MainResolution,
    pub watch: Watch,
}

/// Whether the session hears of changes to a project's files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Watch {
    Watching,
    /// No [`SessionEvent::FilesChanged`] comes.
    Unavailable {
        reason: String,
    },
}

/// A project of the session, and the clients that hold it open.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SessionProject {
    #[serde(flatten)]
    pub project: ProjectInfo,
    /// Their ids.
    pub clients: Vec<u64>,
    /// The compiles asked for in it that run or wait, and the last that ended
    /// of each main file.
    pub compiles: Vec<JobInfo>,
}

/// An attached client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ClientInfo {
    pub id: u64,
    pub kind: ClientKind,
    /// What it calls itself.
    pub name: String,
}

/// The session as a client sees it.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    pub pid: u32,
    /// Why the session is private, one process's own that nothing else can
    /// join. `None` in the app's.
    pub reason: Option<String>,
    pub version: String,
    pub data_dir: String,
    pub projects: Vec<SessionProject>,
    pub clients: Vec<ClientInfo>,
    /// Maleficium or its engine was replaced since the session began.
    pub updated: bool,
    /// How many times a job had moved on, for the events to go by
    /// ([`JobInfo`]).
    pub rev: u64,
    /// The TeX files are not on this computer: the next compile installs them.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub tex_install: Option<TexInstall>,
}

/// How long a project stays open once no client holds it.
const UNREFERENCED_FOR: Duration = Duration::from_secs(10 * 60);

/// An open project of the session, with all that is held of it.
pub(crate) struct Open {
    pub(crate) project: Project,
    /// Each client that holds it: its opens less its closes.
    refs: BTreeMap<u64, u32>,
    /// The watcher, or why there is none, once a holder started it.
    watching: Option<Result<Arc<Watching>, String>>,
    /// Held by the one who starts the watcher.
    starting: Arc<Mutex<()>>,
    /// When it opened, or a client last let go of it.
    last_held: Instant,
}

impl Open {
    fn new(project: Project) -> Self {
        Self {
            project,
            refs: BTreeMap::new(),
            watching: None,
            starting: Default::default(),
            last_held: Instant::now(),
        }
    }

    /// Drop every ref of `client`.
    fn let_go(&mut self, client: u64) {
        if self.refs.remove(&client).is_some() {
            self.last_held = Instant::now();
        }
    }
}

/// What `f` makes of the open project `p` stands for, which is `p` itself when
/// none was open.
fn with_open<T>(cx: &Service, p: &Project, f: impl FnOnce(&mut Open) -> T) -> T {
    let mut is_new = false;
    let made = f(cx.projects().entry(p.id()).or_insert_with(|| {
        is_new = true;
        Open::new(p.clone())
    }));
    if is_new {
        let path = p.root().to_string_lossy().into_owned();
        let what = SessionWhat::ProjectOpened { path };
        cx.log().add(LogEntry::session(Some(p.id()), what));
    }
    made
}

/// The open project of `p`'s folder, remembered as used now. One that cannot be
/// remembered is open all the same.
pub(crate) fn opened(cx: &Service, p: &Project) -> Project {
    let open = with_open(cx, p, |open| open.project.clone());
    if let Err(e) = p.remember() {
        cx.problem(
            Some(p.id()),
            format!("the project is open but not remembered: {e}"),
        );
    }
    open
}

/// Why a watcher ended.
const ENDED: &str = "the project folder was moved or replaced, or its watcher failed";

fn watch_of(watching: Option<&Result<Arc<Watching>, String>>) -> Watch {
    let reason = match watching {
        Some(Ok(w)) if !w.ended() => return Watch::Watching,
        Some(Ok(_)) => ENDED,
        Some(Err(reason)) => reason,
        None => "no watcher has started yet",
    };
    let reason = reason.to_owned();
    Watch::Unavailable { reason }
}

/// Whether the project's watcher still answers, once it has told of every change
/// it heard of so far.
pub(crate) fn is_watched(cx: &Service, root: RootId) -> bool {
    let watching = cx.projects().get(&root).and_then(|o| o.watching.clone());
    watching.is_some_and(|w| w.is_ok_and(|w| w.flush()))
}

/// Start the project's watcher when it has none, or the one it has ended.
fn watch(cx: &Service, p: &Project, starting: &Mutex<()>) -> Watch {
    let one = mfw_project::lock(starting);
    let root = p.id();
    if is_watched(cx, root) {
        return Watch::Watching;
    }
    // The watcher is the session's own: it must not keep the session alive.
    let session = Arc::downgrade(&cx.0);
    let started = watch::start(p, cx.owns(), move |by, changes| {
        if let Some(session) = session.upgrade() {
            files_changed(&Service(session), root, by, changes);
        }
    });
    let started = Some(started.map(Arc::new));
    let watch = watch_of(started.as_ref());
    if let Some(open) = cx.projects().get_mut(&root) {
        open.watching = started.clone();
    }
    drop(one);
    if let Some(Err(reason)) = started {
        unwatched(cx, root, &reason);
    }
    watch
}

/// Log that the changes to the project's files go unheard.
fn unwatched(cx: &Service, root: RootId, reason: &str) {
    let reason = reason.to_owned();
    let what = SessionWhat::WatchUnavailable { reason };
    cx.log().add(LogEntry::session(Some(root), what).warn());
}

/// Tell the clients what the project's watcher saw change by the client `by`,
/// or from outside, and log what came from outside.
fn files_changed(cx: &Service, root: RootId, by: Option<u64>, changes: Vec<WatchEvent>) {
    let open = |o: &Open| (o.project.clone(), o.watching.clone());
    let Some((p, watching)) = cx.projects().get(&root).map(open) else {
        return;
    };
    cx.bus().publish(&SessionEvent::FilesChanged {
        root_id: root,
        changes: changes.clone(),
        origin: by.map_or(Origin::External, Origin::Client),
    });
    main_file(cx, &p);
    if by.is_some() {
        return;
    }
    if watching.is_some_and(|w| w.is_ok_and(|w| w.ended())) {
        return unwatched(cx, root, ENDED);
    }
    let mut lost = unsaved::files(&p);
    lost.retain(|rel| changes.iter().any(|c| c.rel == *rel));
    cx.log().add(LogEntry::changed_on_disk(root, changes));
    if !lost.is_empty() {
        let kind = LogKind::file(FileOp::Conflict, lost);
        cx.log()
            .add(LogEntry::new(Actor::App, Some(root), kind).warn());
    }
}

/// The main file of the open project `p` as of now.
pub(crate) fn main_file(cx: &Service, p: &Project) -> MainResolution {
    live::with(p, |_| ());
    resolve_main(cx, p)
}

/// Resolve the main file again after an operation that may have changed `root`.
/// The index has the change already, so no folder is walked.
pub(crate) fn operated(cx: &Service, root: RootId) {
    let p = cx.projects().get(&root).map(|o| o.project.clone());
    if let Some(p) = p {
        resolve_main(cx, &p);
    }
}

/// The user opened `rel` of `root` in the window, which does not open `root`.
pub(crate) fn viewed(cx: &Service, root: RootId, rel: &Utf8UnixPath) {
    let p = cx.projects().get(&root).map(|o| o.project.clone());
    if let Some(p) = p {
        mainfile::opened(&p, rel);
        resolve_main(cx, &p);
    }
}

/// The one place that resolves a main file: the clients hear of it when it
/// changed, in the order it did.
fn resolve_main(cx: &Service, p: &Project) -> MainResolution {
    mainfile::resolve(p, |main| {
        let (root_id, main) = (p.id(), main.clone());
        cx.bus()
            .publish(&SessionEvent::MainChanged { root_id, main });
    })
}

fn project(cx: &Service, p: &Project, watch: Watch) -> ProjectInfo {
    ProjectInfo {
        root_id: p.id(),
        path: p.root().to_string_lossy().into_owned(),
        main: main_file(cx, p),
        watch,
    }
}

/// Take a ref of `client` to the project: one more when it `opens` it, else
/// only its first. An open also starts a watcher again that ended or could not
/// start.
pub(crate) fn hold(cx: &Service, p: &Project, client: u64, opens: bool) -> Watch {
    let (p, starting, watching) = with_open(cx, p, |open| {
        let refs = open.refs.entry(client).or_default();
        if opens || *refs == 0 {
            *refs += 1;
        }
        let watching = open.watching.clone();
        (open.project.clone(), open.starting.clone(), watching)
    });
    if !opens && watching.is_some() {
        return watch_of(watching.as_ref());
    }
    watch(cx, &p, &starting)
}

/// Open the folder at `path` for `client`, which starts with no unsaved text
/// in it.
pub(crate) fn open_project(cx: &Service, path: &str, client: u64) -> Result<ProjectInfo, String> {
    let p = &cx.open(path)?;
    cx.unsaved().lift(client, Some(p.id()));
    let watch = hold(cx, p, client, true);
    sweep(cx, Instant::now());
    Ok(project(cx, p, watch))
}

/// Drop one ref of `client` to `root`, and its unsaved texts there.
pub(crate) fn close_project(cx: &Service, root: RootId, client: u64) {
    if let Some(open) = cx.projects().get_mut(&root) {
        match open.refs.get_mut(&client) {
            Some(refs) if *refs > 1 => *refs -= 1,
            _ => open.let_go(client),
        }
    }
    cx.unsaved().lift(client, Some(root));
}

/// Drop everything `client` holds.
pub(crate) fn detach(cx: &Service, client: u64) {
    let who = cx.clients().remove(&client);
    cx.bus().senders().remove(&client);
    let let_go = |(root, open): (&RootId, &mut Open)| {
        open.let_go(client);
        *root
    };
    let open: Vec<_> = cx.projects().iter_mut().map(let_go).collect();
    cx.unsaved().lift(client, None);
    open.into_iter().for_each(|root| operated(cx, root));
    if let Some(ClientInfo { kind, name, .. }) = who
        && kind == ClientKind::Agent
    {
        let what = SessionWhat::AgentLeft { name };
        cx.log().add(LogEntry::session(None, what));
    }
}

/// Close every project no client has held for [`UNREFERENCED_FOR`] at `now`:
/// its watcher stops, and its index goes with the last job that still runs there,
/// which reads the disk. The next op that names the project opens it again.
pub(crate) fn sweep(cx: &Service, now: Instant) {
    let unheld = |_: &RootId, open: &mut Open| {
        open.refs.is_empty() && now.saturating_duration_since(open.last_held) >= UNREFERENCED_FOR
    };
    let closed = {
        let mut projects = cx.projects();
        let closed: Vec<_> = projects.extract_if(unheld).collect();
        for (root_id, _) in &closed {
            cx.bus()
                .publish(&SessionEvent::ProjectClosed { root_id: *root_id });
        }
        closed
    };
    for (root, _) in closed {
        let what = SessionWhat::ProjectClosed;
        cx.log().add(LogEntry::session(Some(root), what));
    }
}

/// This session, its clients, and every project open in it, by path.
pub(crate) fn info(cx: &Service) -> SessionInfo {
    let updated = cx.stale().is_some();
    // Before the projects: the events tell of a compile in one opened since.
    let (rev, compiles) = crate::compile::compiles(cx);
    let open: Vec<_> = cx
        .projects()
        .values()
        .map(|o| {
            let clients = o.refs.keys().copied().collect();
            (o.project.clone(), clients, watch_of(o.watching.as_ref()))
        })
        .collect();
    let mut projects: Vec<_> = open
        .into_iter()
        .map(|(p, clients, watch)| SessionProject {
            project: project(cx, &p, watch),
            clients,
            compiles: compiles
                .iter()
                .filter(|(root, _)| *root == p.id())
                .map(|(_, compile)| compile.clone())
                .collect(),
        })
        .collect();
    projects.sort_by(|a, b| a.project.path.cmp(&b.project.path));
    let clients = cx.clients();
    SessionInfo {
        pid: std::process::id(),
        reason: cx.private().map(str::to_owned),
        version: env!("CARGO_PKG_VERSION").to_string(),
        data_dir: cx.dirs().data().to_string_lossy().into_owned(),
        projects,
        clients: clients.values().cloned().collect(),
        updated,
        rev,
        tex_install: tex::to_install(&cx.engine().tex),
    }
}

/// Tell the clients which pdf the main file of `out` has now, in every open
/// project that holds it.
pub(crate) fn output_changed(cx: &Service, out: &MainOutputs) {
    let path = out.main();
    let stamp = match output_stamp(out) {
        Ok(stamp) => stamp,
        Err(e) => {
            let what = format!("the outputs of {} were not looked at: {e}", path.display());
            return cx.problem(None, what);
        }
    };
    let open: Vec<_> = cx.projects().values().map(|o| o.project.clone()).collect();
    for p in open {
        if let Ok(main) = rel_to(p.root(), &path) {
            let (root_id, stamp) = (p.id(), stamp.clone());
            cx.bus().publish(&SessionEvent::OutputChanged {
                root_id,
                main,
                stamp,
            });
        }
    }
}

/// Whether the files the session runs from are still those it began with.
pub(crate) struct Updates {
    identity: Identity,
    /// The first file found replaced.
    found: OnceLock<PathBuf>,
    log: Arc<Log>,
}

impl Updates {
    pub(crate) fn new(identity: Identity, log: Arc<Log>) -> Self {
        Self {
            identity,
            found: OnceLock::new(),
            log,
        }
    }

    /// A file that is replaced now. The clients hear of the first one found.
    pub(crate) fn check(&self) -> Option<PathBuf> {
        let changed = self.identity.changed()?;
        if self.found.set(changed.clone()).is_ok() {
            let path = changed.to_string_lossy().into_owned();
            self.log.bus.publish(&SessionEvent::Updated { path });
            let what = SessionWhat::Updated;
            self.log.add(LogEntry::session(None, what).warn());
        }
        Some(changed)
    }

    /// The first file found replaced, now or before.
    pub(crate) fn stale(&self) -> Option<PathBuf> {
        self.found.get().cloned().or_else(|| self.check())
    }
}

/// One thing that happened in the session.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(
    tag = "event",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SessionEvent {
    /// The session let go of a project that no client held any more.
    ProjectClosed { root_id: RootId },
    /// The project's main file is another one, or found another way.
    MainChanged {
        root_id: RootId,
        main: MainResolution,
    },
    /// Files the project shows changed on disk. The client that wrote them
    /// does not hear of it. No changes: some were missed, so any file may have.
    FilesChanged {
        root_id: RootId,
        changes: Vec<WatchEvent>,
        origin: Origin,
    },
    /// A compile of `main` ended, or its outputs were cleaned: the pdf it has
    /// now, which a failed compile leaves as it was. `None` without one.
    OutputChanged {
        root_id: RootId,
        #[ts(as = "String")]
        main: Utf8UnixPathBuf,
        stamp: Option<OutputStamp>,
    },
    /// The file at `path`, Maleficium or its engine, was replaced: nothing
    /// runs until a restart. Comes once.
    Updated { path: String },
    /// A job asked for in `root_id` moved on, to where `job` says. `rev` counts
    /// these events ([`JobInfo`]).
    Job {
        root_id: RootId,
        rev: u64,
        job: JobInfo,
    },
    /// The compile `job` printed a line.
    JobLine {
        root_id: RootId,
        job: String,
        text: String,
    },
    /// The log has a new entry. Two at once may come in either order: `seq`
    /// has it.
    Log(LogEntry),
}

/// Who changed files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Origin {
    /// Anything outside the session.
    External,
    /// The client of this id.
    Client(u64),
}

/// What a job does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum JobKind {
    Compile,
    Bundle,
    Preview,
}

/// The subscribed clients' channels by client. One goes with its client, or at
/// the next publish once its receiver is gone. Clones share them.
#[derive(Clone, Default)]
pub(crate) struct Bus(Arc<Mutex<HashMap<u64, Sender<SessionEvent>>>>);

impl Bus {
    fn senders(&self) -> MutexGuard<'_, HashMap<u64, Sender<SessionEvent>>> {
        mfw_project::lock(&self.0)
    }

    pub(crate) fn publish(&self, event: &SessionEvent) {
        let writer = match event {
            SessionEvent::FilesChanged {
                origin: Origin::Client(id),
                ..
            } => Some(*id),
            _ => None,
        };
        self.senders()
            .retain(|id, s| writer == Some(*id) || s.send(event.clone()).is_ok());
    }

    /// A channel for `client`; its earlier channel, if any, ends.
    pub(crate) fn subscribe(&self, client: u64) -> Receiver<SessionEvent> {
        let (tx, rx) = channel();
        self.senders().insert(client, tx);
        rx
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Response;
    use crate::compile::{JobState, JobStatus};
    use crate::testing::{call, folder, try_call};
    use crate::{Attached, ServiceConfig};
    use serde_json::json;
    use std::sync::mpsc::TryRecvError;

    fn open(by: &Attached, dir: &std::path::Path) -> ProjectInfo {
        match call(by, "projectOpen", json!({"path": dir})) {
            Response::ProjectOpen(p) => p,
            other => panic!("{other:?}"),
        }
    }

    /// A session lists its open projects with their main files. The index
    /// shows the unsaved text laid last by any client, until that client lifts
    /// it, opens the project again, closes it or goes. A text is unsaved while it is not
    /// what the disk holds, whether or not the index shows it.
    #[test]
    fn a_session_holds_its_projects_and_its_clients_unsaved_texts() {
        let cx = &Service::new(ServiceConfig::scratch());
        let dir = folder("session-info");
        for name in ["empty", "paper"] {
            std::fs::create_dir_all(dir.join(name)).unwrap();
        }
        std::fs::write(dir.join("paper/main.tex"), "\\documentclass{article}").unwrap();
        let (a, b) = (
            cx.attach(ClientKind::Window, "window"),
            cx.attach(ClientKind::Agent, "agent"),
        );
        let (paper, empty) = (open(&a, &dir.join("paper")), open(&b, &dir.join("empty")));
        assert_eq!(paper.main.rel, Some("main.tex".into()));
        assert_eq!(empty.main.rel, None);
        let i = info(cx);
        assert_eq!(i.pid, std::process::id());
        assert_eq!(i.reason.as_deref(), Some("it is a test's"));
        assert_eq!(i.data_dir, cx.dirs().data().to_string_lossy());
        let held = |project, by: &Attached| SessionProject {
            project,
            clients: vec![by.id()],
            compiles: Vec::new(),
        };
        assert_eq!(i.projects, [held(empty, &b), held(paper.clone(), &a)]);
        let kinds: Vec<_> = i.clients.iter().map(|c| (c.id, c.kind)).collect();
        assert_eq!(
            kinds,
            [(a.id(), ClientKind::Window), (b.id(), ClientKind::Agent)]
        );

        let id = paper.root_id;
        let p = &cx.project(id).unwrap();
        let lay = |by: &Attached, rel: &str, text: Option<&str>| {
            let params = json!({"rootId": id, "rel": rel, "text": text});
            call(by, "bufferSync", params);
        };
        let shown = || {
            let text = |l: &live::Live| l.index.get("main.tex").unwrap().text.map(str::to_owned);
            live::with(p, text).unwrap()
        };
        let unsaved = || unsaved::files(p);
        let disk = "\\documentclass{article}";

        lay(&a, "main.tex", Some("a"));
        lay(&b, "main.tex", Some("b"));
        assert_eq!(shown(), "b", "the newest");
        lay(&a, "main.tex", Some("a again"));
        assert_eq!(shown(), "a again", "the newest, whoever attached last");
        lay(&a, "main.tex", None);
        assert_eq!(shown(), "b", "lifting one text leaves the other client's");
        lay(&a, "main.tex", Some("a"));
        open(&b, &dir.join("paper"));
        assert_eq!(shown(), "a", "opening the project lifts the caller's alone");
        lay(&b, "main.tex", Some("b"));
        drop(b.clone());
        assert_eq!(shown(), "b", "a clone is the same client, still here");
        drop(b);
        assert_eq!(shown(), "a", "a client's texts go with it");
        call(&a, "projectClose", json!({"rootId": id}));
        assert_eq!(shown(), disk, "closing the project lifts the caller's");
        assert!(unsaved().is_empty());

        lay(&a, "main.tex", Some(disk));
        assert!(unsaved().is_empty(), "the same as the disk");
        lay(&a, "new.tex", Some(""));
        lay(&a, "main.tex", Some("a"));
        let c = cx.attach(ClientKind::Window, "window");
        lay(&c, "main.tex", Some(disk));
        assert_eq!(unsaved(), ["main.tex", "new.tex"], "a's, under c's");
        std::fs::write(dir.join("paper/main.tex"), "a\r\n").unwrap();
        lay(&c, "main.tex", None);
        lay(&a, "main.tex", Some("a\n"));
        assert_eq!(unsaved(), ["main.tex", "new.tex"], "other line endings");
        lay(&a, "main.tex", Some("a\r\n"));
        assert_eq!(unsaved(), ["new.tex"]);
    }

    /// A project stays open while a client holds it: each close takes back one
    /// open, a client that goes lets go of all of its own, and an op that names
    /// a project holds it. One nobody has held for ten minutes closes. Clients
    /// hear of changes to its files, except of their own.
    #[test]
    fn a_project_is_open_while_held_and_its_clients_hear_of_its_files() {
        let cx = &Service::new(ServiceConfig::scratch());
        let dir = &folder("session-held");
        std::fs::write(dir.join("main.tex"), "x").unwrap();
        let (a, b) = (
            cx.attach(ClientKind::Window, "window"),
            cx.attach(ClientKind::Agent, "agent"),
        );
        let (to_a, to_b) = (a.subscribe(), b.subscribe());
        let id = open(&a, dir).root_id;
        open(&a, dir);
        assert_eq!(open(&b, dir).watch, Watch::Watching);

        // What a client hears up to the change of `rel`: who changed which file.
        let changes = |heard: &Receiver<SessionEvent>, rel: &str| {
            let mut all = Vec::new();
            while !all.iter().any(|(_, r)| r == rel) {
                let event = heard.recv_timeout(Duration::from_secs(20));
                if let SessionEvent::FilesChanged {
                    root_id,
                    changes,
                    origin,
                } = event.unwrap()
                {
                    assert_eq!(root_id, id);
                    // macOS also reports a file made just before the watch began.
                    let changes = changes.into_iter().filter(|c| c.rel != "main.tex");
                    all.extend(changes.map(|c| (origin, c.rel.to_string())));
                }
            }
            all.dedup();
            all
        };
        let save = json!({"rootId": id, "rel": "saved.tex", "text": "a's", "base": null});
        call(&a, "fileSave", save);
        let saved = (Origin::Client(a.id()), "saved.tex".to_owned());
        assert_eq!(changes(&to_b, "saved.tex"), std::slice::from_ref(&saved));
        std::fs::write(dir.join("outside.tex"), "x").unwrap();
        let outside = [(Origin::External, "outside.tex".to_owned())];
        assert_eq!(changes(&to_a, "outside.tex"), outside, "not a's own save");
        let mut heard = changes(&to_b, "outside.tex");
        // The system may tell of the save again.
        heard.retain(|change| *change != saved);
        assert_eq!(heard, outside);
        // So are a's replace, its undo and a restore, each heard before the next.
        let b_hears = |what: &str| {
            let after = format!("after-{what}.tex");
            std::fs::write(dir.join(&after), "x").unwrap();
            let mut heard = changes(&to_b, &after);
            if !heard.iter().any(|(_, rel)| rel == "saved.tex") {
                heard.extend(changes(&to_b, "saved.tex"));
            }
            heard.retain(|(_, rel)| rel == "saved.tex");
            heard.dedup();
            assert_eq!(heard, std::slice::from_ref(&saved), "{what}");
        };
        let plan = json!({"rootId": id, "query": {"pattern": "a's"}, "replacement": "replaced"});
        let Response::ReplacePreview(plan) = call(&a, "replacePreview", plan) else {
            panic!("no plan");
        };
        let apply = json!({"rootId": id, "token": plan.token});
        let Response::ReplaceApply(done) = call(&a, "replaceApply", apply) else {
            panic!("not replaced");
        };
        b_hears("replace");
        call(
            &a,
            "replaceUndo",
            json!({"rootId": id, "batch": done.batch}),
        );
        b_hears("undo");
        // The undo kept the replaced text.
        let restore = json!({"rootId": id, "rel": "saved.tex", "rev": "2"});
        let restore = json!({"op": "historyRestore", "params": restore});
        a.blob(serde_json::from_value(restore).unwrap()).unwrap();
        let text = std::fs::read_to_string(dir.join("saved.tex")).unwrap();
        assert_eq!(text, "replaced");
        b_hears("restore");
        // What a client hears besides the log and the files, of which the
        // system may tell late or again.
        let told = |event: &SessionEvent| {
            !matches!(
                event,
                SessionEvent::Log(_) | SessionEvent::FilesChanged { .. }
            )
        };
        call(&b, "mainSet", json!({"rootId": id, "rel": "main.tex"}));
        let heard =
            std::iter::from_fn(|| to_a.recv_timeout(Duration::from_secs(20)).ok()).find(told);
        assert!(
            matches!(heard, Some(SessionEvent::MainChanged { root_id, main }) if root_id == id && main.rel == Some("main.tex".into()))
        );
        // It follows a rename, by an agent too.
        for (from, to) in [("main.tex", "paper.tex"), ("paper.tex", "main.tex")] {
            let rename = json!({"rootId": id, "oldRel": from, "newRel": to});
            call(&b, "fileRename", rename);
            let heard =
                std::iter::from_fn(|| to_a.recv_timeout(Duration::from_secs(20)).ok()).find(told);
            assert!(
                matches!(heard, Some(SessionEvent::MainChanged { main, .. }) if main.rel == Some(to.into())),
                "{to}"
            );
        }

        // Another folder took the project's place: the next open watches that one.
        let moved = &dir.with_extension("moved");
        let _ = std::fs::remove_dir_all(moved);
        std::fs::rename(dir, moved).unwrap();
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("main.tex"), "x").unwrap();
        let watch = || info(cx).projects.pop().unwrap().project.watch;
        assert!(!is_watched(cx, id), "it notices");
        assert!(matches!(watch(), Watch::Unavailable { .. }));
        assert_eq!(open(&b, dir).watch, Watch::Watching);
        std::fs::write(dir.join("again.tex"), "x").unwrap();
        let heard = changes(&to_a, "again.tex");
        assert!(
            heard.iter().all(|(by, _)| *by == Origin::External),
            "{heard:?}"
        );

        let holders = || -> Option<Vec<u64>> {
            let mut projects = info(cx).projects;
            projects.pop().map(|p| p.clients)
        };
        let close = |by: &Attached| call(by, "projectClose", json!({"rootId": id}));
        let in_minutes = |n: u64| Instant::now() + Duration::from_secs(n * 60);
        close(&a);
        assert_eq!(holders(), Some(vec![a.id(), b.id()]), "opened twice");
        close(&a);
        assert_eq!(holders(), Some(vec![b.id()]));
        sweep(cx, in_minutes(11));
        assert_eq!(holders(), Some(vec![b.id()]), "held");
        drop(b);
        to_b.try_iter().for_each(drop);
        let left = to_b.try_recv().unwrap_err();
        assert_eq!(left, TryRecvError::Disconnected, "a client that left");
        sweep(cx, in_minutes(9));
        assert_eq!(holders(), Some(vec![]));
        sweep(cx, in_minutes(11));
        assert_eq!(holders(), None);
        let heard = to_a.try_iter().filter(told).last();
        assert!(matches!(heard, Some(SessionEvent::ProjectClosed { root_id }) if root_id == id));
        close(&a);
        assert_eq!(holders(), None, "a close opens nothing");
        call(&a, "fileStat", json!({"rootId": id, "rel": "main.tex"}));
        assert_eq!(holders(), Some(vec![a.id()]), "named again");

        // A closed project is wholly gone, its watcher too, though a job still
        // has it. Its id opens it anew, while its folder is there.
        let _job = cx.project(id).unwrap();
        assert!(is_watched(cx, id));
        let watching = cx.projects()[&id].watching.clone().unwrap().unwrap();
        let watching = Arc::downgrade(&{ watching });
        close(&a);
        sweep(cx, in_minutes(11));
        assert!(watching.upgrade().is_none());
        std::fs::remove_dir_all(dir).unwrap();
        assert!(cx.project(id).is_err());
        std::fs::create_dir_all(dir).unwrap();
        // One that no client asked for closes like any other.
        cx.project(id).unwrap();
        sweep(cx, in_minutes(9));
        assert_eq!(holders(), Some(vec![]));
        sweep(cx, in_minutes(11));
        assert_eq!(holders(), None);

        // A watcher that could not start is tried again on the next open.
        let p = &cx.project(id).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        hold(cx, p, a.id(), false);
        assert!(matches!(watch(), Watch::Unavailable { .. }));
        std::fs::create_dir_all(dir).unwrap();
        open(&a, dir);
        assert_eq!(watch(), Watch::Watching);
    }

    /// One main file for every client: an agent that names none compiles what the
    /// window hears of. The comment of the chapter opened last decides, whatever
    /// happens while another file shows, until the user chooses.
    #[test]
    fn the_window_and_an_agent_have_one_main_file() {
        let cx = &Service::new(ServiceConfig::scratch());
        let dir = &folder("session-main");
        let write = |rel: &str, text: &str| std::fs::write(dir.join(rel), text).unwrap();
        let class = "\\documentclass{article}";
        write("appendix.tex", class);
        write("ch.tex", "%!TEX root = thesis.tex");
        write("thesis.tex", "\\input{ch}");
        let (window, agent) = (
            cx.attach(ClientKind::Window, "window"),
            cx.attach(ClientKind::Agent, "agent"),
        );
        let events = window.subscribe();
        let opened = open(&window, dir);
        let id = opened.root_id;
        let shows = |rel: &str| {
            let shows = json!({"rootId": id, "rel": rel, "opened": true});
            call(&window, "viewReport", shows);
        };
        let shown = std::cell::RefCell::new(opened.main);
        // The main file both have, as the window hears it and the agent compiles it.
        let both = || {
            let Response::CompileStart(started) =
                call(&agent, "compileStart", json!({"rootId": id}))
            else {
                panic!("not started");
            };
            call(
                &agent,
                "jobPoll",
                json!({"job": started.job, "waitMs": 60_000}),
            );
            for event in events.try_iter() {
                if let SessionEvent::MainChanged { root_id, main } = event
                    && main.rev > shown.borrow().rev
                {
                    assert_eq!(root_id, id);
                    shown.replace(main);
                }
            }
            let info = info(cx).projects.pop().unwrap().project.main;
            assert_eq!(info, *shown.borrow());
            assert_eq!(info.rel.as_ref(), Some(&started.main_rel));
            started.main_rel.into_string()
        };
        assert_eq!(both(), "appendix.tex");
        shows("ch.tex");
        assert_eq!(both(), "thesis.tex");
        // The chapter's tab may be closed from here on.
        shows("fig.png");

        let trashed = std::cell::RefCell::new(String::new());
        let trash = || {
            let gone = json!({"rootId": id, "rel": "thesis.tex", "confirm": "thesis.tex"});
            let Response::FileTrash(gone) = call(&window, "fileTrash", gone) else {
                panic!("not deleted");
            };
            trashed.replace(gone.token);
        };
        let undo = || {
            let token = trashed.borrow().clone();
            call(
                &window,
                "fileUndoTrash",
                json!({"rootId": id, "token": token}),
            );
        };
        let set = |rel: &str| {
            call(&window, "mainSet", json!({"rootId": id, "rel": rel}));
        };
        let rename = |from: &str, to: &str| {
            let rename = json!({"rootId": id, "oldRel": from, "newRel": to});
            call(&window, "fileRename", rename);
        };
        let neighbour = || {
            let shows = json!({"rootId": id, "rel": "appendix.tex"});
            call(&window, "viewReport", shows);
        };
        let steps: [(&str, &dyn Fn(), &str); 10] = [
            ("a tab closes onto its neighbour", &neighbour, "thesis.tex"),
            ("the main file is deleted", &trash, "appendix.tex"),
            ("the delete is undone", &undo, "thesis.tex"),
            (
                "an agent edits a file",
                &|| write("ch.tex", "%!TEX root=thesis.tex\n"),
                "thesis.tex",
            ),
            ("a document comes", &|| write("0.tex", class), "thesis.tex"),
            ("the main file shows", &|| shows("thesis.tex"), "thesis.tex"),
            (
                "the chapter is renamed",
                &|| rename("ch.tex", "ch1.tex"),
                "thesis.tex",
            ),
            (
                "a file with no comment shows",
                &|| shows("0.tex"),
                "appendix.tex",
            ),
            ("the user chooses", &|| set("0.tex"), "0.tex"),
            (
                "the choice is renamed",
                &|| rename("0.tex", "1.tex"),
                "1.tex",
            ),
        ];
        for (what, step, main) in steps {
            step();
            assert_eq!(both(), main, "{what}");
        }
        // The window hears of a change from outside with nobody asking.
        std::fs::remove_file(dir.join("1.tex")).unwrap();
        let heard = std::iter::from_fn(|| events.recv_timeout(Duration::from_secs(20)).ok())
            .find_map(|event| match event {
                SessionEvent::MainChanged { main, .. } => main.rel,
                _ => None,
            });
        assert_eq!(heard, Some("appendix.tex".into()));
        for rel in ["appendix.tex", "thesis.tex"] {
            std::fs::remove_file(dir.join(rel)).unwrap();
        }
        write("ch1.tex", "");
        write("ch2.tex", "");
        let why = try_call(&agent, "compileStart", json!({"rootId": id})).unwrap_err();
        assert!(why.contains("no main file"), "{why}");
    }

    fn has_ended(job: &JobInfo) -> bool {
        matches!(job.state, JobState::Ended { .. })
    }

    /// What a client holds of a project's compiles that took `info` and `heard`
    /// the events, as [`JobInfo`] says.
    fn held(info: &SessionInfo, root: RootId, heard: &[SessionEvent]) -> Vec<JobInfo> {
        let project = info.projects.iter().find(|p| p.project.root_id == root);
        let mut held = project.unwrap().compiles.clone();
        for event in heard {
            let SessionEvent::Job {
                root_id: of,
                rev,
                job,
            } = event
            else {
                continue;
            };
            if *of != root || *rev <= info.rev || job.kind != JobKind::Compile {
                continue;
            }
            let ended = has_ended(job);
            held.retain(|h| h.id != job.id && !(ended && has_ended(h) && h.main == job.main));
            held.push(job.clone());
        }
        held.sort_by(|a, b| a.id.cmp(&b.id));
        held
    }

    /// A client that comes while an agent compiles learns of it from the
    /// session's info, with its progress, and hears how it ends. Whenever the info
    /// was read, it and the events after it give the same compiles, also when
    /// some of those events were heard before the answer.
    #[test]
    fn a_client_that_comes_at_any_time_holds_the_same_compiles() {
        let cx = &Service::new(ServiceConfig::scratch());
        let dir = &folder("session-compiles");
        let script = [
            json!({"compile": [{"err": "note: Running TeX ..."}, {"hang": "pipes-open"}]}),
            json!({"compile": [{"exit": 1}]}),
            json!({"compile": []}),
        ];
        let script = script.map(|entry| entry.to_string()).join("\n");
        std::fs::write(dir.join("fake-engine.jsonl"), script).unwrap();
        for main in ["main.tex", "other.tex"] {
            std::fs::write(dir.join(main), "x").unwrap();
        }
        let (window, agent) = (
            cx.attach(ClientKind::Window, "window"),
            cx.attach(ClientKind::Agent, "agent"),
        );
        let events = window.subscribe();
        let id = open(&agent, dir).root_id;
        let start = |main: &str| {
            let main = json!({"rootId": id, "mainRel": main});
            let Response::CompileStart(started) = call(&agent, "compileStart", main) else {
                panic!("not started");
            };
            started.job
        };
        let ends = |job: &str| {
            call(&agent, "jobPoll", json!({"job": job, "waitMs": 60_000}));
        };
        let mut infos = vec![info(cx)];
        let running = start("main.tex");
        infos.push(info(cx));
        let began = Instant::now();
        while held(infos.last().unwrap(), id, &[])[0].progress.pass == 0 {
            assert!(began.elapsed().as_secs() < 30, "it reports no pass");
            std::thread::sleep(Duration::from_millis(10));
            infos.push(info(cx));
        }

        let late = cx.attach(ClientKind::Window, "late");
        let to_late = late.subscribe();
        let Response::SessionInfo(seen) = call(&late, "sessionInfo", json!({})) else {
            panic!("no info");
        };
        let [compile] = &held(&seen, id, &[])[..] else {
            panic!("not one compile: {seen:?}");
        };
        assert_eq!((&compile.id, compile.actor), (&running, Actor::Agent));
        assert!(matches!(compile.state, JobState::Running { since_ms } if since_ms > 0));
        assert_eq!(compile.progress.pass, 1);

        let waiting = start("main.tex");
        infos.push(info(cx));
        let states = held(infos.last().unwrap(), id, &[]);
        assert!(matches!(states[1].state, JobState::Waiting), "{states:?}");
        call(&agent, "jobCancel", json!({"job": running}));
        ends(&running);
        infos.push(info(cx));
        ends(&waiting);
        infos.push(info(cx));
        ends(&start("other.tex"));

        let last = info(cx);
        let now = held(&last, id, &[]);
        let status = |job: &JobInfo| match &job.state {
            JobState::Ended { outcome } => outcome.status(),
            state => panic!("{state:?}"),
        };
        let ended: Vec<_> = now.iter().map(|j| (j.main.as_str(), status(j))).collect();
        let want = [
            ("main.tex", JobStatus::Failed),
            ("other.tex", JobStatus::Success),
        ];
        assert_eq!(ended, want);
        let heard: Vec<_> = events.try_iter().collect();
        for info in &infos {
            assert_eq!(held(info, id, &heard), now, "from {}", info.rev);
        }
        let heard: Vec<_> = to_late.try_iter().collect();
        assert_eq!(held(&seen, id, &heard), now);
        let ends = |e: &&SessionEvent| matches!(e, SessionEvent::Job { job, .. } if job.id == running && has_ended(job));
        assert_eq!(heard.iter().filter(ends).count(), 1);
    }

    /// Every compile that ran tells the clients once which pdf its main file
    /// has, before the job's outcome. A failed compile leaves the earlier pdf, and
    /// so does one stopped in the middle of its own, which nobody reads meanwhile.
    /// A clean tells of each main file whose pdf went with it, and is refused
    /// while any main file of the folder compiles.
    #[test]
    fn clients_hear_which_pdf_a_compile_or_a_clean_left() {
        let cx = &Service::new(ServiceConfig::scratch());
        let dir = &folder("session-output");
        std::fs::create_dir_all(dir.join("ch")).unwrap();
        let writes = |pdf: &str| json!({"compile": [{"write": {"path": format!("{{outdir}}/{pdf}"), "text": "%PDF"}}]});
        let half = json!({"path": "{outdir}/main.pdf", "text": "%PDF, cut off"});
        let stops =
            json!({"compile": [{"write_partial": half}, {"out": "half"}, {"hang": "pipes-open"}]});
        let script = [
            writes("main.pdf"),
            json!({"compile": [{"exit": 1}]}),
            stops,
            writes("other.pdf"),
        ];
        let script = script.map(|entry| entry.to_string()).join("\n");
        std::fs::write(dir.join("fake-engine.jsonl"), script).unwrap();
        let script = writes("deep.pdf").to_string();
        std::fs::write(dir.join("ch/fake-engine.jsonl"), script).unwrap();
        for main in ["main.tex", "other.tex", "ch/deep.tex"] {
            std::fs::write(dir.join(main), "x").unwrap();
        }
        let (window, agent) = (
            cx.attach(ClientKind::Window, "window"),
            cx.attach(ClientKind::Agent, "agent"),
        );
        let id = open(&window, dir).root_id;
        let events = window.subscribe();
        let start = |main: &str| {
            let main = json!({"rootId": id, "mainRel": main});
            let Response::CompileStart(started) = call(&agent, "compileStart", main) else {
                panic!("not started");
            };
            started.job
        };
        // The pdfs heard of up to the end of the agent's compile.
        let ended = || {
            let mut heard = Vec::new();
            loop {
                match events.recv_timeout(Duration::from_secs(30)).unwrap() {
                    SessionEvent::OutputChanged {
                        root_id,
                        main,
                        stamp,
                    } => {
                        assert_eq!(root_id, id);
                        heard.push((main.to_string(), stamp));
                    }
                    SessionEvent::Job { job, .. } if has_ended(&job) => return heard,
                    _ => {}
                }
            }
        };
        let compile = |main: &str| {
            start(main);
            ended()
        };
        let left = |main: &str| {
            let p = &cx.project(id).unwrap();
            let out = mfw_project::outputs::outputs_of(p, Utf8UnixPath::new(main)).unwrap();
            output_stamp(&out).unwrap()
        };
        let first = compile("main.tex");
        assert!(left("main.tex").is_some());
        assert_eq!(first, [("main.tex".to_owned(), left("main.tex"))]);
        assert_eq!(compile("main.tex"), first, "a failed compile");

        let stopped = start("main.tex");
        loop {
            let event = events.recv_timeout(Duration::from_secs(30)).unwrap();
            if matches!(event, SessionEvent::JobLine { text, .. } if text == "half") {
                break;
            }
        }
        let shown =
            json!({"op": "outputPdfBytes", "params": {"rootId": id, "mainRel": "main.tex"}});
        let shown = window.blob(serde_json::from_value(shown).unwrap());
        assert_eq!(shown.unwrap(), b"%PDF", "read while the engine writes");
        for main in ["main.tex", "other.tex"] {
            let clean = json!({"rootId": id, "mainRel": main});
            let why = try_call(&window, "outputsClean", clean).unwrap_err();
            assert!(why.contains("a compile or an export is running"), "{why}");
        }
        call(&agent, "jobCancel", json!({"job": stopped}));
        assert_eq!(ended(), first, "a compile stopped in the pdf");
        for main in ["other.tex", "ch/deep.tex"] {
            assert!(left(main).is_none());
            let heard = compile(main);
            assert!(left(main).is_some());
            assert_eq!(heard, [(main.to_owned(), left(main))]);
        }

        // One whose source is gone too had its pdf there.
        std::fs::remove_file(dir.join("other.tex")).unwrap();
        let clean = json!({"rootId": id, "mainRel": "main.tex"});
        call(&window, "outputsClean", clean);
        let heard: Vec<_> = events
            .try_iter()
            .filter_map(|event| match event {
                SessionEvent::OutputChanged { main, stamp, .. } => Some((main.to_string(), stamp)),
                _ => None,
            })
            .collect();
        let gone = ["main.tex", "other.tex"].map(|main| (main.to_owned(), None));
        assert_eq!(heard, gone, "cleaned");
        assert!(left("ch/deep.tex").is_some());
    }

    /// A file is one file, whichever project names it: here one of a folder that
    /// is open as a project and of the project around it. Unsaved text of it shows
    /// in both, whichever it came through and whichever opened first. Clients hear
    /// of its pdf in both, and an export from one knows how the last compile from
    /// the other ended.
    #[test]
    fn projects_that_overlap_share_their_files() {
        let cx = &Service::new(ServiceConfig::scratch());
        let dir = &folder("session-overlap");
        let paper = &dir.join("paper");
        std::fs::create_dir_all(paper).unwrap();
        std::fs::write(paper.join("main.tex"), "old").unwrap();
        let pdf = json!({"path": "{outdir}/main.pdf", "text": "%PDF%%EOF"});
        let script = format!(
            "{}\n{}",
            json!({"compile": [{"write": pdf}]}),
            json!({"compile": [{"exit": 1}]})
        );
        std::fs::write(paper.join("fake-engine.jsonl"), script).unwrap();
        let (window, agent) = (
            cx.attach(ClientKind::Window, "window"),
            cx.attach(ClientKind::Agent, "agent"),
        );
        let events = window.subscribe();
        type Named<'a> = (&'a Attached, RootId, &'a str);
        let lay = |(by, id, rel): Named, text: Option<&str>| {
            let params = json!({"rootId": id, "rel": rel, "text": text});
            call(by, "bufferSync", params);
        };
        let finds = |(by, id, _): Named| {
            let query = json!({"rootId": id, "query": {"pattern": "typed"}});
            let Response::SearchText(found) = call(by, "searchText", query) else {
                panic!("no result");
            };
            found.hits
        };
        let inner = (&window, open(&window, paper).root_id, "main.tex");
        lay(inner, Some("typed before"));
        let outer = (&agent, open(&agent, dir).root_id, "paper/main.tex");
        assert_eq!(finds(outer), 1, "opened after the text was laid");

        let unsaved = |(_, id, _): Named| unsaved::files(&cx.project(id).unwrap());
        for (typing, other) in [(inner, outer), (outer, inner)] {
            lay(typing, Some("old, typed"));
            assert_eq!(unsaved(typing), [typing.2]);
            assert_eq!(unsaved(other), [other.2]);
            assert_eq!(finds(other), 1);
            lay(typing, None);
            assert!(unsaved(other).is_empty());
            assert_eq!(finds(other), 0);
        }
        // A link inside the project leads to the same file.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("paper", dir.join("link")).unwrap();
            lay((outer.0, outer.1, "link/main.tex"), Some("x"));
            assert_eq!(unsaved(inner), [inner.2]);
            assert_eq!(unsaved(outer), [outer.2]);
            lay((outer.0, outer.1, "link/main.tex"), None);
            // Only who types through the link itself keeps it from a delete.
            let other = cx.attach(ClientKind::Agent, "other");
            let trash = json!({"rootId": outer.1, "rel": "link", "confirm": "link"});
            lay((outer.0, outer.1, "link/main.tex"), Some("x"));
            let why = try_call(&other, "fileTrash", trash.clone()).unwrap_err();
            assert_eq!(why, "unsaved in an editor: link/main.tex");
            lay((outer.0, outer.1, "link/main.tex"), None);
            lay(outer, Some("x"));
            call(&other, "fileTrash", trash);
            lay(outer, None);
            // One laid over a file that then becomes a link is of the file it leads to.
            let (main, b) = (paper.join("main.tex"), paper.join("b.tex"));
            lay(inner, Some("x"));
            std::fs::rename(&main, &b).unwrap();
            std::os::unix::fs::symlink("b.tex", &main).unwrap();
            assert_eq!(unsaved(outer), ["paper/b.tex"]);
            std::fs::rename(&b, &main).unwrap();
            lay(inner, None);
        }

        let compile = |(by, id, rel): Named| {
            let start = json!({"rootId": id, "mainRel": rel});
            let Response::CompileStart(started) = call(by, "compileStart", start) else {
                panic!("not started");
            };
            call(by, "jobPoll", json!({"job": started.job, "waitMs": 60_000}));
        };
        // The projects told of the pdf, by the main file's path there, and
        // whether there is one.
        let told = || {
            let pdfs = events.try_iter().filter_map(|event| match event {
                SessionEvent::OutputChanged {
                    root_id,
                    main,
                    stamp,
                } => Some(((root_id, main.to_string()), stamp.is_some())),
                _ => None,
            });
            pdfs.collect::<BTreeMap<_, _>>()
        };
        let both = |pdf| BTreeMap::from([inner, outer].map(|(_, id, rel)| ((id, rel.into()), pdf)));
        compile(outer);
        assert_eq!(told(), both(true));
        compile(inner);
        let info = json!({"rootId": outer.1, "mainRel": outer.2, "logTail": null});
        let Response::OutputInfo(info) = call(&agent, "outputInfo", info) else {
            panic!("no info");
        };
        assert_eq!(info.last.unwrap().status, JobStatus::Failed);
        let dest = folder("session-overlap-out").join("a.pdf");
        let export = json!({"rootId": outer.1, "mainRel": outer.2, "dest": dest});
        let Response::ExportPdf(exported) = call(&agent, "exportPdf", export) else {
            panic!("not exported");
        };
        assert!(exported.warning.is_some(), "the last compile failed");
        told();
        let clean = json!({"rootId": outer.1, "mainRel": outer.2});
        call(&agent, "outputsClean", clean);
        assert_eq!(told(), both(false));
    }

    /// No operation changes a file under the unsaved text of another client,
    /// whichever project either names it through, nor a folder with one in it,
    /// nor makes a file again whose text is all that is left. A client's own
    /// texts are its own business.
    #[test]
    fn a_file_with_unsaved_text_is_changed_by_its_own_client_alone() {
        for (around, own) in [(false, false), (false, true), (true, false), (true, true)] {
            let cx = &Service::new(ServiceConfig::scratch());
            let dir = &folder("session-spares");
            let paper = &dir.join("paper");
            let on_disk = [
                "main.tex",
                "saved.tex",
                "moved.tex",
                "ch/a.tex",
                "free.tex",
                "gone.tex",
                "back.tex",
                "replaced.tex",
                "undone.tex",
                "restored.tex",
                "same.tex",
            ];
            std::fs::create_dir_all(paper.join("ch")).unwrap();
            for rel in on_disk {
                std::fs::write(paper.join(rel), format!("old {rel}")).unwrap();
            }
            let (window, agent) = (
                cx.attach(ClientKind::Window, "window"),
                cx.attach(ClientKind::Agent, "agent"),
            );
            let writer = if own { &window } else { &agent };
            let typed_in = open(&window, paper).root_id;
            let id = open(writer, if around { dir } else { paper }).root_id;
            let at = |rel: &str| format!("{}{rel}", if around { "paper/" } else { "" });
            let run = |op: &str, mut params: serde_json::Value| {
                params["rootId"] = json!(id);
                if op == "historyRestore" {
                    let restore = serde_json::from_value(json!({"op": op, "params": params}));
                    return writer.blob(restore.unwrap()).map(|_| None);
                }
                match try_call(writer, op, params)? {
                    Response::ReplaceUndo(undone) if !undone.skipped.is_empty() => {
                        Err(undone.skipped[0].reason.clone())
                    }
                    answer => Ok(Some(answer)),
                }
            };
            let plan = |rel: &str| {
                let query = json!({"pattern": format!("old {rel}")});
                let params = json!({"query": query, "replacement": "new"});
                let Ok(Some(Response::ReplacePreview(plan))) = run("replacePreview", params) else {
                    panic!("no plan");
                };
                assert_eq!(plan.replacements, 1);
                plan.token
            };
            let delete = |rel: &str| {
                let gone = json!({"rel": at(rel), "confirm": at(rel)});
                let Ok(Some(Response::FileTrash(gone))) = run("fileTrash", gone) else {
                    panic!("not deleted");
                };
                gone.token
            };

            delete("gone.tex");
            let deleted = delete("back.tex");
            let token = plan("undone.tex");
            let Ok(Some(Response::ReplaceApply(replace))) =
                run("replaceApply", json!({"token": token}))
            else {
                panic!("not replaced");
            };
            let save = |rel: &str, base: Option<String>| json!({"rel": at(rel), "text": "saved", "base": base});
            let old = |rel: &str| Some(format!("old {rel}"));
            run("fileSave", save("restored.tex", old("restored.tex"))).unwrap();
            let kept = json!({"rel": at("restored.tex")});
            let Ok(Some(Response::HistoryList(kept))) = run("historyList", kept) else {
                panic!("no history");
            };
            let rev = &kept.revisions.last().unwrap().rev;

            let lay = |rel: &str, text: String| {
                let params = json!({"rootId": typed_in, "rel": rel, "text": text});
                call(&window, "bufferSync", params);
            };
            let sty = "maleficium-interactive.sty";
            let texts = [
                "saved.tex",
                "gone.tex",
                "moved.tex",
                "ch/a.tex",
                "taken.tex",
                "main.tex",
                "back.tex",
                "replaced.tex",
                "undone.tex",
                "restored.tex",
                sty,
            ];
            for rel in texts {
                lay(rel, format!("old {rel}, typed"));
            }
            lay("same.tex", "old same.tex".to_owned());
            // The window takes the text of its open files itself.
            let open_files = if own {
                vec![at("replaced.tex")]
            } else {
                vec![]
            };
            let rename = |from: &str, to: &str| json!({"oldRel": at(from), "newRel": at(to)});
            let trash = json!({"rel": at("main.tex"), "confirm": at("main.tex")});
            let apply = json!({"token": plan("replaced.tex"), "keepOpen": open_files});
            let changes = [
                ("fileSave", "saved.tex", save("saved.tex", old("saved.tex"))),
                ("fileSave", "gone.tex", save("gone.tex", None)),
                ("fileRename", "moved.tex", rename("moved.tex", "b.tex")),
                ("fileRename", "ch/a.tex", rename("ch", "parts")),
                ("fileRename", "taken.tex", rename("free.tex", "taken.tex")),
                (
                    "packageAddInteractive",
                    sty,
                    json!({"mainRel": at("main.tex")}),
                ),
                ("fileTrash", "main.tex", trash),
                ("fileUndoTrash", "back.tex", json!({"token": deleted})),
                ("replaceApply", "replaced.tex", apply),
                ("replaceUndo", "undone.tex", json!({"batch": replace.batch})),
                (
                    "historyRestore",
                    "restored.tex",
                    json!({"rel": at("restored.tex"), "rev": rev}),
                ),
            ];
            let files = || {
                let folders = [paper.clone(), paper.join("ch"), paper.join("parts")];
                let entries = folders.iter().filter_map(|f| std::fs::read_dir(f).ok());
                let paths = entries.flatten().map(|e| e.unwrap().path());
                let texts = paths.map(|p| (p.clone(), std::fs::read(p).ok()));
                texts.collect::<BTreeMap<_, _>>()
            };
            for (op, rel, params) in changes {
                let case = format!("{op} {rel}, around: {around}, own: {own}");
                let before = files();
                let done = run(op, params);
                if own {
                    assert!(done.is_ok(), "{case}: {done:?}");
                    assert_eq!(files() == before, op == "replaceApply", "{case}");
                } else {
                    let why = done.unwrap_err();
                    let want = format!("unsaved in an editor: {}", at(rel));
                    assert!(why.ends_with(&want), "{case}: {why}");
                    assert_eq!(files(), before, "{case}");
                }
            }
            // A text that the disk holds is saved.
            run("fileSave", save("same.tex", old("same.tex"))).unwrap();
        }
    }

    /// Once the engine is replaced no compile runs. The clients hear of it
    /// once, and one that comes later is told. An engine that is only missing
    /// is no update: a compile says that it cannot start it.
    #[test]
    fn a_replaced_engine_makes_the_session_stale() {
        let dir = &folder("session-updated");
        std::fs::write(dir.join("main.tex"), "x").unwrap();
        let mut config = ServiceConfig::scratch();
        let fake = config.engine.exe.take().unwrap();
        let engine = dir.join("engine");
        std::fs::copy(&fake, &engine).unwrap();
        config.engine.exe = Some(engine.clone());
        let cx = &Service::new(config);
        let window = cx.attach(ClientKind::Window, "window");
        let events = window.subscribe();
        let id = open(&window, dir).root_id;
        assert_eq!(cx.stale(), None);
        assert!(!info(cx).updated);

        let away = dir.join("engine.away");
        std::fs::rename(&engine, &away).unwrap();
        let Response::CompileStart(started) = call(&window, "compileStart", json!({"rootId": id}))
        else {
            panic!("another operation answered");
        };
        let failed = json!({"job": started.job, "waitMs": 60_000});
        let Response::JobPoll(record) = call(&window, "jobPoll", failed) else {
            panic!("another operation answered");
        };
        let why = serde_json::to_string(&record.outcome).unwrap();
        assert!(why.contains("cannot start"), "{why}");
        assert!(!info(cx).updated);
        std::fs::rename(&away, &engine).unwrap();

        let new = dir.join("engine.new");
        // Longer by a byte: a copy keeps the modification time on Windows.
        let mut bytes = std::fs::read(&fake).unwrap();
        bytes.push(0);
        std::fs::write(&new, bytes).unwrap();
        std::fs::rename(&new, &engine).unwrap();
        for _ in 0..2 {
            let refused = try_call(&window, "compileStart", json!({"rootId": id}));
            let why = refused.unwrap_err();
            assert!(why.contains("was updated"), "{why}");
        }
        assert_eq!(cx.stale(), Some(engine.clone()));
        assert!(info(cx).updated);
        let heard: Vec<_> = events
            .try_iter()
            .filter_map(|event| match event {
                SessionEvent::Updated { path } => Some(PathBuf::from(path)),
                _ => None,
            })
            .collect();
        assert_eq!(heard, [engine]);
        assert!(!cx.gives_way(), "the window offers a restart");
        drop(window);
        assert!(cx.gives_way());
    }

    /// What a client asks right after a write of the service sees it, before the
    /// watcher tells of it.
    #[test]
    fn a_read_right_after_a_write_sees_it() {
        let cx = &Service::new(ServiceConfig::scratch());
        let dir = &folder("session-own-writes");
        std::fs::write(dir.join("main.tex"), "\\ref{old}").unwrap();
        let by = &cx.attach(ClientKind::Agent, "agent");
        let id = open(by, dir).root_id;
        assert!(is_watched(cx, id));
        // The keys that main.tex refers to, and the files.
        let seen = || {
            let main = json!({"rootId": id, "mainRel": "main.tex"});
            let Response::LabelsRefs(found) = call(by, "labelsRefs", main) else {
                panic!("no references");
            };
            let p = &cx.project(id).unwrap();
            let files = |l: &live::Live| l.index.iter().map(|f| f.rel.to_string()).collect();
            let files: Vec<String> = live::with(p, files);
            let refs: Vec<_> = found.refs.into_iter().map(|r| r.key).collect();
            format!("{} in {}", refs.join(" "), files.join(" "))
        };
        assert_eq!(seen(), "old in main.tex");
        let mut after = Vec::new();
        let mut run = |op: &str, mut params: serde_json::Value| {
            params["rootId"] = json!(id);
            let answer = call(by, op, params);
            after.push(format!("{op}: {}", seen()));
            answer
        };
        let save = json!({"rel": "main.tex", "text": "\\ref{newer}", "base": "\\ref{old}"});
        run("fileSave", save);
        run(
            "fileSave",
            json!({"rel": "a.tex", "text": "a", "base": null}),
        );
        run("fileRename", json!({"oldRel": "a.tex", "newRel": "b.tex"}));
        let trash = json!({"rel": "b.tex", "confirm": "b.tex"});
        let Response::FileTrash(trashed) = run("fileTrash", trash) else {
            panic!("no token");
        };
        run("fileUndoTrash", json!({"token": trashed.token}));
        run("packageAddInteractive", json!({"mainRel": "main.tex"}));
        let restore = json!({"rootId": id, "rel": "main.tex", "rev": "1"});
        let restore = json!({"op": "historyRestore", "params": restore});
        by.blob(serde_json::from_value(restore).unwrap()).unwrap();
        after.push(format!("historyRestore: {}", seen()));
        assert_eq!(
            after,
            [
                "fileSave: newer in main.tex",
                "fileSave: newer in a.tex main.tex",
                "fileRename: newer in b.tex main.tex",
                "fileTrash: newer in main.tex",
                "fileUndoTrash: newer in b.tex main.tex",
                "packageAddInteractive: newer in b.tex main.tex maleficium-interactive.sty",
                "historyRestore: old in b.tex main.tex maleficium-interactive.sty",
            ]
        );
    }

    #[test]
    fn a_subscriber_that_subscribes_again_ends_its_earlier_channel() {
        let cx = Service::new(ServiceConfig::scratch());
        let (window, other) = (
            cx.attach(ClientKind::Window, "window"),
            cx.attach(ClientKind::Window, "window"),
        );
        let (old, _others) = (window.subscribe(), other.subscribe());
        let _new = window.subscribe();
        assert!(old.recv().is_err(), "the old channel ends");
        assert_eq!(cx.bus().senders().len(), 2);
    }
}
