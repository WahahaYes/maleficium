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

/// The state of one session: open projects with their live indexes and
/// watchers, clients, jobs, and held replace plans. Clones share the same state, so a
/// worker thread can carry one. Each test builds its own.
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
/// Clones are the same client, whose overlays and project refs go with the last
/// of them.
#[derive(Clone)]
pub struct Attached(Arc<Client>);

struct Client {
    service: Service,
    kind: ClientKind,
    /// The key of its events' channel, its overlays and its project refs.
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
    roots: Roots,
    jobs: compile::Jobs,
    log: Arc<log::Log>,
    projects: Mutex<HashMap<RootId, session::Open>>,
    indexes: Indexes,
    overlays: Mutex<Vec<session::Overlay>>,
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
        let indexes = Indexes::default();
        Self(Arc::new(State {
            roots: Roots::new(config.dirs.clone()),
            config,
            jobs: Default::default(),
            log,
            projects: Default::default(),
            owns: OwnWrites::new(&indexes),
            indexes,
            overlays: Default::default(),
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
        !self.has_window() && self.jobs().is_idle() && self.stale().is_some()
    }
    pub(crate) fn has_window(&self) -> bool {
        let clients = self.clients();
        clients
            .values()
            .any(|client| client.kind == ClientKind::Window)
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
    /// The folders projects are opened at.
    pub fn roots(&self) -> &Roots {
        &self.0.roots
    }
    /// The project `id`, open here or remembered.
    pub fn project(&self, id: RootId) -> Result<Project<'_>, String> {
        self.roots().project(id)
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
    pub(crate) fn bus(&self) -> &session::Bus {
        &self.log().bus
    }
    /// The open projects. Locked before the index registry and the bus, and
    /// never together with the overlays or for an entry of the log.
    pub(crate) fn projects(&self) -> MutexGuard<'_, HashMap<RootId, session::Open>> {
        let lock = self.0.projects.lock();
        lock.unwrap_or_else(PoisonError::into_inner)
    }
    /// The attached clients.
    pub(crate) fn clients(&self) -> MutexGuard<'_, BTreeMap<u64, session::ClientInfo>> {
        let lock = self.0.clients.lock();
        lock.unwrap_or_else(PoisonError::into_inner)
    }
    pub(crate) fn indexes(&self) -> &Indexes {
        &self.0.indexes
    }
    /// The clients' unsaved texts, one per client and file, in the order they
    /// were laid. Locked before an index, never under one.
    pub(crate) fn overlays(&self) -> MutexGuard<'_, Vec<session::Overlay>> {
        let lock = self.0.overlays.lock();
        lock.unwrap_or_else(PoisonError::into_inner)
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
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use mfw_project::engine::EngineCfg;
use mfw_project::live::Indexes;
use mfw_project::replace::Plans;
use mfw_project::watch::OwnWrites;
use mfw_project::{Dirs, Project, RootId, Roots, proc};
use serde::Serialize;
use ts_rs::TS;
