//! The service behind every client (the window, MCP, the command line): a
//! session over [`mfw_project`] and [`mfw_papers`], and its compile and export
//! jobs. No Tauri dependency.

pub mod api;
pub mod compile;
mod document;
pub mod log;
pub mod session;
#[cfg(test)]
mod testing;

pub use compile::{CompileOutcome, JobStatus};

/// What a [`Service`] is built from.
#[derive(Debug, Clone)]
pub struct ServiceConfig {
    pub dirs: Dirs,
    pub engine: EngineCfg,
    /// Why other processes cannot join the session; none for the app's.
    pub private: Option<String>,
    pub log: log::LogSink,
}

/// The state of one session: open projects with their watchers, clients,
/// jobs, and held replace plans. Clones share the same state, so a worker
/// thread can carry one. Each test builds its own.
#[derive(Clone)]
pub struct Service(Arc<State>);

#[cfg(any(test, feature = "test-support"))]
impl ServiceConfig {
    /// A test's: scratch dirs, and the fake engine, whose runs the
    /// `fake-engine.jsonl` beside a main file scripts.
    pub fn scratch() -> Self {
        Self {
            dirs: Dirs::scratch(),
            engine: mfw_project::testing::fake_engine_cfg(),
            private: Some("it is a test's".to_owned()),
            log: log::LogSink::Memory,
        }
    }
}

/// What a client is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ClientKind {
    /// The app's window.
    Window,
    /// An agent over MCP.
    Agent,
    /// The command line.
    Cli,
}

/// Who did something: a person, an agent, or the app itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum Actor {
    User,
    Agent,
    App,
}

/// One client of a [`Service`]: it calls the operations as the [`Actor`] its
/// kind stands for.
/// Clones are the same client, whose unsaved texts and project refs go with the last
/// of them.
#[derive(Clone)]
pub struct Attached(Arc<Client>);

struct Client {
    service: Service,
    kind: ClientKind,
    /// The key of its events' channel, its unsaved texts and its project refs.
    id: u64,
}

impl Drop for Client {
    fn drop(&mut self) {
        session::detach(&self.service, self.id);
    }
}

impl Attached {
    pub(crate) fn service(&self) -> &Service {
        &self.0.service
    }
    pub(crate) fn id(&self) -> u64 {
        self.0.id
    }
    pub(crate) fn actor(&self) -> Actor {
        match self.0.kind {
            ClientKind::Window | ClientKind::Cli => Actor::User,
            ClientKind::Agent => Actor::Agent,
        }
    }

    /// Every later [`session::SessionEvent`], until the receiver is dropped or
    /// this client subscribes again.
    pub fn subscribe(&self) -> std::sync::mpsc::Receiver<session::SessionEvent> {
        self.service().bus().subscribe(self.id())
    }
}

struct State {
    config: ServiceConfig,
    jobs: compile::Jobs,
    log: Arc<log::Log>,
    projects: Mutex<HashMap<RootId, session::Open>>,
    unsaved: Unsaved,
    plans: Plans,
    owns: OwnWrites,
    exit: proc::CancelToken,
    clients: Mutex<BTreeMap<u64, session::ClientInfo>>,
    /// How many clients attached.
    attached: AtomicU64,
    updates: Arc<session::Updates>,
}

impl Service {
    /// A session over `config`. Records the [`proc::Identity`] of this
    /// program and the engine, and puts its check into the engine config,
    /// which every child spawn runs first ([`Service::stale`]).
    pub fn new(mut config: ServiceConfig) -> Self {
        let exe = proc::own_program().ok();
        let files: Vec<&Path> = exe
            .as_deref()
            .into_iter()
            .chain(config.engine.exe.as_deref())
            .collect();
        let identity = proc::Identity::record(&files);
        let log = Arc::new(log::Log::new(config.log.clone()));
        log.add(log::LogEntry::session(
            None,
            log::SessionWhat::Started {
                version: env!("CARGO_PKG_VERSION").to_owned(),
                pid: std::process::id(),
                data_dir: config.dirs.data().to_string_lossy().into_owned(),
            },
        ));
        let updates = Arc::new(session::Updates::new(identity, log.clone()));
        let check = updates.clone();
        config.engine.precheck = Some(Arc::new(move || check.check()));
        Self(Arc::new(State {
            config,
            jobs: Default::default(),
            log,
            projects: Default::default(),
            owns: Default::default(),
            unsaved: Default::default(),
            plans: Default::default(),
            exit: Default::default(),
            clients: Default::default(),
            attached: Default::default(),
            updates,
        }))
    }
    /// A new client of the session, called `name` wherever it is told of.
    pub fn attach(&self, kind: ClientKind, name: &str) -> Attached {
        let id = self.0.attached.fetch_add(1, Ordering::Relaxed);
        let name = name.to_owned();
        let who = session::ClientInfo { id, kind, name };
        self.clients().insert(id, who.clone());
        session::sweep(self, Instant::now());
        if kind == ClientKind::Agent {
            let what = log::SessionWhat::AgentConnected { name: who.name };
            self.log().add(log::LogEntry::session(None, what));
        }
        Attached(Arc::new(Client {
            service: self.clone(),
            kind,
            id,
        }))
    }
    /// This program or the engine, once it was found replaced since the
    /// session began. Looks when none was yet.
    pub fn stale(&self) -> Option<PathBuf> {
        self.0.updates.stale()
    }
    /// Whether this session should end for the version that is installed now:
    /// it was found replaced, no job runs, and there is no window to offer the
    /// user a restart.
    pub fn gives_way(&self) -> bool {
        let is_window = |client: &session::ClientInfo| client.kind == ClientKind::Window;
        let has_window = self.clients().values().any(is_window);
        !has_window && self.jobs().is_idle() && self.stale().is_some()
    }
    pub fn dirs(&self) -> &Dirs {
        &self.0.config.dirs
    }
    pub fn engine(&self) -> &EngineCfg {
        &self.0.config.engine
    }
    /// Why other processes cannot join the session.
    pub(crate) fn private(&self) -> Option<&str> {
        self.0.config.private.as_deref()
    }
    /// The project at the folder `path`, open from now on.
    pub fn open(&self, path: &str) -> Result<Project, String> {
        let p = Project::open(path, self.dirs(), self.unsaved())?;
        Ok(session::opened(self, &p))
    }
    /// The project `id`, open from now on: one that is not is opened if an
    /// earlier session or this one had it open.
    pub fn project(&self, id: RootId) -> Result<Project, String> {
        if let Some(open) = self.projects().get(&id) {
            return Ok(open.project.clone());
        }
        let p = Project::reopen(id, self.dirs(), self.unsaved())?;
        Ok(session::opened(self, &p))
    }
    pub(crate) fn jobs(&self) -> &compile::Jobs {
        &self.0.jobs
    }
    /// Fired once on exit ([`Service::shutdown`]): stops the children of
    /// work outside jobs (the in-app article, the document structure).
    pub(crate) fn exit_token(&self) -> &proc::CancelToken {
        &self.0.exit
    }
    pub(crate) fn log(&self) -> &log::Log {
        &self.0.log
    }
    /// Log that something failed which no operation or job answers for, in the
    /// project `root` when it is about one.
    pub fn problem(&self, root: Option<RootId>, message: String) {
        let what = log::SessionWhat::Problem { message };
        self.log().add(log::LogEntry::session(root, what).warn());
    }
    pub(crate) fn bus(&self) -> &session::Bus {
        &self.log().bus
    }
    /// The open projects, each with all that the session holds of it. Locked to
    /// look one up or change it, and for nothing slower: never while a main file, an
    /// index, the unsaved texts or the log is locked, nor the other way round, and never
    /// while a watcher is waited for, whose thread locks it too. Only the bus is
    /// locked under it.
    pub(crate) fn projects(&self) -> MutexGuard<'_, HashMap<RootId, session::Open>> {
        mfw_project::lock(&self.0.projects)
    }
    /// The attached clients.
    pub(crate) fn clients(&self) -> MutexGuard<'_, BTreeMap<u64, session::ClientInfo>> {
        mfw_project::lock(&self.0.clients)
    }
    /// The clients' unsaved texts, which every open project shares.
    pub(crate) fn unsaved(&self) -> &Unsaved {
        &self.0.unsaved
    }
    pub(crate) fn plans(&self) -> &Plans {
        &self.0.plans
    }
    /// What the clients wrote, for the watchers to tell whose a change is.
    pub(crate) fn owns(&self) -> &OwnWrites {
        &self.0.owns
    }
}

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use mfw_project::engine::EngineCfg;
use mfw_project::replace::Plans;
use mfw_project::watch::OwnWrites;
use mfw_project::{Dirs, Project, RootId, Unsaved, proc};
use serde::Serialize;
use ts_rs::TS;
