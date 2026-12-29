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
    let changed = SessionEvent::FilesChanged {
        root_id: root,
        changes: changes.clone(),
    };
    cx.bus().publish_but(by, &changed);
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
            self.log.bus.publish(&SessionEvent::Updated);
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
    },
    /// A compile of `main` ended, or its outputs were cleaned: the pdf it has
    /// now, which a failed compile leaves as it was. `None` without one.
    OutputChanged {
        root_id: RootId,
        #[ts(as = "String")]
        main: Utf8UnixPathBuf,
        stamp: Option<OutputStamp>,
    },
    /// Maleficium or its engine was replaced: nothing runs until a restart.
    /// Comes once.
    Updated,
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
        self.publish_but(None, event);
    }

    /// Tell every client but `writer`, who did what `event` tells.
    fn publish_but(&self, writer: Option<u64>, event: &SessionEvent) {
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
