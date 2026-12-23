//! Shared core behind every adapter (desktop commands, MCP server): session
//! roots and fs ops, compile and engine outputs, SyncTeX, the project index,
//! search and replace, structure, history, templates, and export. No Tauri
//! dependency.

pub mod api;
pub mod article_shelf;
pub mod bundle;
pub mod compile;
pub mod document;
pub mod engine;
pub mod eventlog;
pub mod export;
pub mod mainfile;
pub mod outputs;
pub mod papers;
pub mod raster;
pub mod reader_style;
pub mod reflow;
pub mod replace;
pub mod search;
pub mod session;
pub mod structure;
pub mod synctex;
pub mod templates;
pub mod theme;
pub mod widgets;

pub use compile::{CompileOutcome, JobStatus};
pub use outputs::{
    clean_outputs, engine_log, log_file, output_info, output_pdf_bytes, outputs_of, tex_log,
    tex_log_file, write_engine_log,
};
pub use synctex::{forward, inverse};

/// The engine binary, the format dumps it is handed, and the stale-install
/// check every engine child runs first ([`Core::new`] sets it).
#[derive(Clone, Default)]
pub struct EngineCfg {
    pub exe: Option<PathBuf>,
    pub dumps: Option<PathBuf>,
    pub precheck: Option<proc::Precheck>,
}

impl std::fmt::Debug for EngineCfg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EngineCfg")
            .field("exe", &self.exe)
            .field("dumps", &self.dumps)
            .field("precheck", &self.precheck.is_some())
            .finish()
    }
}

impl EngineCfg {
    /// `MFW_ENGINE`, else the engine beside this executable (where the
    /// bundler and tauri-build put it); `MFW_DUMPS`, else the dev tree's
    /// dumps in a debug build.
    pub fn from_env() -> Self {
        Self {
            exe: env_path("MFW_ENGINE").or_else(engine_beside_exe),
            dumps: env_path("MFW_DUMPS").or_else(reflow::convert::dev_dumps),
            precheck: None,
        }
    }

    /// The engine binary, or an error saying how to name one.
    pub fn require_exe(&self) -> Result<&Path, String> {
        self.exe.as_deref().ok_or_else(|| {
            String::from(
                "no engine beside this executable: set MFW_ENGINE to its path (--mcp and export also take --engine)",
            )
        })
    }
}

fn engine_beside_exe() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let name = format!("maleficium-engine{}", std::env::consts::EXE_SUFFIX);
    Some(exe.parent()?.join(name)).filter(|p| p.is_file())
}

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

#[cfg(any(test, feature = "test-support"))]
impl Core {
    /// A test's core on its own `dirs`, the engine from the environment.
    pub fn with_dirs(dirs: Dirs) -> Self {
        Self::new(CoreConfig {
            dirs,
            engine: EngineCfg::from_env(),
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
    converter: std::sync::Mutex<Option<Arc<dyn reflow::convert::Converter>>>,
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
            converter: Default::default(),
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
    /// The converter exports use instead of the bundled engine: tests
    /// install one that needs no engine.
    #[cfg(test)]
    pub(crate) fn set_converter(&self, c: Arc<dyn reflow::convert::Converter>) {
        *self.0.converter.lock().unwrap_or_else(|e| e.into_inner()) = Some(c);
    }
    pub(crate) fn converter(&self) -> Option<Arc<dyn reflow::convert::Converter>> {
        self.0
            .converter
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

use std::path::{Path, PathBuf};
use std::sync::Arc;

use mfw_project::dirs::env_path;
use mfw_project::dirs::hash_root;
use mfw_project::fs::{Project, Roots};
use mfw_project::live::Indexes;
use mfw_project::watch::{OwnWrites, Queues, Watchers};
use mfw_project::{Dirs, proc};

/// App-local compile-output home for one project root.
pub fn out_dir_for(base: &Path, root: &str) -> PathBuf {
    base.join("maleficium-out").join(hash_root(root))
}

/// Where the engine writes for one main file: it compiles inside the file's
/// own directory, into an app-cache outdir keyed by that directory.
#[derive(Clone, PartialEq)]
pub struct MainOutputs {
    pub dir: PathBuf,
    pub main_file: String,
    pub outdir: PathBuf,
    pub pdf_name: String,
}

/// Derive the outputs of a canonical main-file path, under the cache dir.
pub fn main_outputs(cache: &Path, main_canon: &Path) -> Result<MainOutputs, String> {
    let dir = main_canon
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .ok_or_else(|| "no parent directory".to_string())?
        .to_path_buf();
    let main_file = main_canon
        .file_name()
        .map(|f| f.to_string_lossy().to_string())
        .ok_or_else(|| "no file name".to_string())?;
    let stem = main_file.strip_suffix(".tex").unwrap_or(&main_file);
    Ok(MainOutputs {
        outdir: out_dir_for(cache, &dir.to_string_lossy()),
        pdf_name: format!("{}.pdf", stem),
        dir,
        main_file,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn out_dir_shards_tmp_per_root() {
        let a = out_dir_for(Path::new("/tmp"), "/home/u/paper");
        let b = out_dir_for(Path::new("/tmp"), "/home/u/other");
        assert_ne!(a, b);
        assert!(a.starts_with("/tmp/maleficium-out"));
        assert!(!a.starts_with("/home/u/paper"));
    }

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

    #[test]
    fn no_engine_names_mfw_engine() {
        let err = EngineCfg::default().require_exe().unwrap_err();
        assert!(err.contains("MFW_ENGINE"), "{err}");
    }

    #[test]
    fn main_outputs_key_by_directory() {
        let cache = Path::new("/c");
        let o = main_outputs(cache, Path::new("/home/u/paper/sub/main.tex")).unwrap();
        assert_eq!(o.dir, PathBuf::from("/home/u/paper/sub"));
        assert_eq!(o.main_file, "main.tex");
        assert_eq!(o.pdf_name, "main.pdf");
        assert_eq!(o.outdir, out_dir_for(cache, "/home/u/paper/sub"));
        assert!(main_outputs(cache, Path::new("main.tex")).is_err());
    }
}
