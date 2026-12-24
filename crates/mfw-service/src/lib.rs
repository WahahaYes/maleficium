//! The service behind every client (the window, MCP, the command line): a
//! session over [`mfw_project`] and [`mfw_papers`], and its compile and export
//! jobs. No Tauri dependency.

pub mod api;
pub mod compile;
mod document;
mod eventlog;
pub mod session;

pub use compile::{CompileOutcome, JobStatus};

/// What a [`Service`] is built from.
#[derive(Debug, Clone)]
pub struct ServiceConfig {
    pub dirs: Dirs,
    pub engine: EngineCfg,
    pub mode: session::SessionMode,
}

/// The state of one session: granted roots, compile jobs, live
/// indexes, and held replace plans. Clones share the same state, so a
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
            mode: session::SessionMode::Private,
        }
    }
}

/// What a client is.
#[derive(Debug, Clone, Copy)]
pub enum ClientKind {
    /// The app's window.
    Window,
    /// An agent over MCP.
    Agent,
    /// The command line.
    Cli,
}

/// One client of a [`Service`]: it calls the operations as the [`Actor`] its
/// kind stands for. Clones are the same client.
#[derive(Clone)]
pub struct Attached {
    service: Service,
    kind: ClientKind,
    /// The key of its events' channel.
    id: u64,
}

impl Attached {
    pub(crate) fn actor(&self) -> Actor {
        match self.kind {
            ClientKind::Window | ClientKind::Cli => Actor::User,
            ClientKind::Agent => Actor::Agent,
        }
    }

    /// Every later [`session::SessionEvent`], until the receiver is dropped or
    /// this client subscribes again.
    pub fn subscribe(&self) -> std::sync::mpsc::Receiver<session::SessionEvent> {
        self.service.0.bus.subscribe(self.id)
    }
}

struct State {
    config: ServiceConfig,
    roots: Roots,
    jobs: compile::Jobs,
    bus: session::Bus,
    indexes: Indexes,
    plans: Plans,
    watchers: Watchers,
    queues: Queues,
    owns: OwnWrites,
    exit: proc::CancelToken,
    /// How many clients attached.
    clients: AtomicU64,
}

impl Service {
    /// A session over `config`. Records the [`proc::Identity`] of this
    /// executable and the engine, and puts its check into the engine config,
    /// which every child spawn runs first.
    pub fn new(mut config: ServiceConfig) -> Self {
        let exe = std::env::current_exe().ok();
        let files: Vec<&Path> = exe
            .as_deref()
            .into_iter()
            .chain(config.engine.exe.as_deref())
            .collect();
        let identity = proc::Identity::record(&files);
        config.engine.precheck = Some(Arc::new(move || identity.changed()));
        Self(Arc::new(State {
            config,
            roots: Default::default(),
            jobs: Default::default(),
            bus: Default::default(),
            indexes: Default::default(),
            plans: Default::default(),
            watchers: Default::default(),
            queues: Default::default(),
            owns: Default::default(),
            exit: Default::default(),
            clients: Default::default(),
        }))
    }
    /// A new client of the session.
    pub fn attach(&self, kind: ClientKind) -> Attached {
        Attached {
            service: self.clone(),
            kind,
            id: self.0.clients.fetch_add(1, Ordering::Relaxed),
        }
    }
    pub fn dirs(&self) -> &Dirs {
        &self.0.config.dirs
    }
    pub fn engine(&self) -> &EngineCfg {
        &self.0.config.engine
    }
    pub(crate) fn mode(&self) -> session::SessionMode {
        self.0.config.mode
    }
    /// The projects open in the session.
    pub fn roots(&self) -> &Roots {
        &self.0.roots
    }
    /// The open project `id`.
    pub fn project<'a>(&'a self, id: &'a str) -> Result<Project<'a>, String> {
        self.roots().project(id, self.dirs())
    }
    pub(crate) fn jobs(&self) -> &compile::Jobs {
        &self.0.jobs
    }
    /// Fired once on exit ([`Service::shutdown`]): stops the children of
    /// work outside jobs (the in-app article, the document structure).
    pub(crate) fn exit_token(&self) -> &proc::CancelToken {
        &self.0.exit
    }
    pub(crate) fn bus(&self) -> &session::Bus {
        &self.0.bus
    }
    pub(crate) fn indexes(&self) -> &Indexes {
        &self.0.indexes
    }
    pub(crate) fn plans(&self) -> &Plans {
        &self.0.plans
    }
    pub(crate) fn watchers(&self) -> &Watchers {
        &self.0.watchers
    }
    pub(crate) fn queues(&self) -> &Queues {
        &self.0.queues
    }
    /// What the session itself wrote, for its watchers to leave out.
    pub(crate) fn owns(&self) -> &OwnWrites {
        &self.0.owns
    }
}

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use maleficium_events::Actor;
use mfw_project::engine::EngineCfg;
use mfw_project::fs::{Project, Roots};
use mfw_project::live::Indexes;
use mfw_project::replace::Plans;
use mfw_project::watch::{OwnWrites, Queues, Watchers};
use mfw_project::{Dirs, proc};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_service_keeps_its_dirs_in_the_test_scratch() {
        let dirs = ServiceConfig::scratch().dirs;
        assert!(
            dirs.data()
                .starts_with(mfw_project::guard::resolved(&std::env::temp_dir()))
        );
        assert_ne!(dirs.data(), dirs.cache());
    }
}
