//! Shared core behind every adapter (desktop commands, MCP server): session
//! roots and fs ops, compile and engine outputs, SyncTeX, the project index,
//! search and replace, structure, history, templates, and export. No Tauri
//! dependency.

pub mod api;
pub mod article_shelf;
pub mod bundle;
pub mod compile;
pub mod document;
pub mod eventlog;
pub mod export;
pub mod mainfile;
pub mod papers;
pub mod raster;
pub mod reader_style;
pub mod reflow;
pub mod replace;
pub mod search;
pub mod session;
pub mod structure;
pub mod templates;
pub mod theme;
pub mod widgets;

pub use compile::{CompileOutcome, JobStatus};

/// What a [`Core`] is built from.
#[derive(Debug, Clone)]
pub struct CoreConfig {
    pub dirs: Dirs,
    pub engine: EngineCfg,
    pub mode: session::SessionMode,
}

/// Session state one adapter owns: granted roots, compile jobs, live
/// indexes, and held replace plans. Clones share the same state, so a
/// worker thread can carry one. Each test builds its own.
#[derive(Clone)]
pub struct Core(Arc<State>);

/// Tests' core: scratch dirs, the engine from the environment.
#[cfg(any(test, feature = "test-support"))]
impl Default for Core {
    fn default() -> Self {
        Self::new(CoreConfig {
            dirs: Dirs::scratch(),
            engine: EngineCfg::from_env(),
            mode: session::SessionMode::Private,
        })
    }
}

#[cfg(test)]
impl Core {
    /// A test's core on its own `dirs`, whose engine is the fake: the
    /// `fake-engine.jsonl` beside a main file scripts its runs.
    pub(crate) fn on_fake_engine(dirs: Dirs) -> Self {
        Self::new(CoreConfig {
            dirs,
            engine: EngineCfg {
                exe: Some(mfw_project::testing::fake_engine()),
                ..Default::default()
            },
            mode: session::SessionMode::Private,
        })
    }
}

struct State {
    config: CoreConfig,
    roots: Roots,
    articles: article_shelf::Shelf,
    jobs: compile::Jobs,
    bus: session::Bus,
    indexes: Indexes,
    plans: replace::Plans,
    watchers: Watchers,
    queues: Queues,
    owns: OwnWrites,
    exit: proc::CancelToken,
}

impl Core {
    /// A session over `config`. Records the [`proc::Identity`] of this
    /// executable and the engine, and puts its check into the engine config,
    /// which every child spawn runs first.
    pub fn new(mut config: CoreConfig) -> Self {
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
            articles: Default::default(),
            jobs: Default::default(),
            bus: Default::default(),
            indexes: Default::default(),
            plans: Default::default(),
            watchers: Default::default(),
            queues: Default::default(),
            owns: Default::default(),
            exit: Default::default(),
        }))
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
        Ok(Project {
            id,
            root: self.roots().get(id)?,
            dirs: self.dirs(),
        })
    }
    pub(crate) fn articles(&self) -> &article_shelf::Shelf {
        &self.0.articles
    }
    pub(crate) fn jobs(&self) -> &compile::Jobs {
        &self.0.jobs
    }
    /// Fired once on exit ([`compile::shutdown`]): stops the children of
    /// work outside jobs (the in-app article, the document structure).
    pub(crate) fn exit_token(&self) -> &proc::CancelToken {
        &self.0.exit
    }
    pub(crate) fn bus(&self) -> &session::Bus {
        &self.0.bus
    }
    /// Every later [`session::SessionEvent`] for subscriber `key`, until the
    /// receiver is dropped or `key` subscribes again.
    pub fn subscribe(&self, key: &str) -> std::sync::mpsc::Receiver<session::SessionEvent> {
        self.0.bus.subscribe(key)
    }
    pub(crate) fn indexes(&self) -> &Indexes {
        &self.0.indexes
    }
    pub(crate) fn plans(&self) -> &replace::Plans {
        &self.0.plans
    }
    pub(crate) fn watchers(&self) -> &Watchers {
        &self.0.watchers
    }
    pub(crate) fn queues(&self) -> &Queues {
        &self.0.queues
    }
    /// What the session itself wrote, for its watchers to leave out.
    pub fn owns(&self) -> &OwnWrites {
        &self.0.owns
    }
}

use std::path::Path;
use std::sync::Arc;

use mfw_project::engine::EngineCfg;
use mfw_project::fs::{Project, Roots};
use mfw_project::live::Indexes;
use mfw_project::watch::{OwnWrites, Queues, Watchers};
use mfw_project::{Dirs, proc};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_core_keeps_its_dirs_in_the_test_scratch() {
        let dirs = Core::default().dirs().clone();
        assert_eq!(dirs, Dirs::scratch());
        assert!(
            dirs.data()
                .starts_with(mfw_project::guard::resolved(&std::env::temp_dir()))
        );
        assert_ne!(dirs.data(), dirs.cache());
    }
}
