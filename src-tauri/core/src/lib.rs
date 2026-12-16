//! Shared core behind every adapter (desktop commands, MCP server): session
//! roots and fs ops, compile and engine outputs, SyncTeX, the project index,
//! search and replace, structure, history, templates, and export. No Tauri
//! dependency.

pub mod api;
pub mod article_shelf;
pub mod builtins;
pub mod bundle;
pub mod compile;
pub mod document;
pub mod engine;
pub mod eventlog;
pub mod export;
pub mod fs;
pub mod guard;
pub mod history;
pub mod index;
pub mod kit;
pub mod liveeq;
pub mod mainfile;
pub mod outputs;
pub mod param_owners;
pub mod proc;
pub mod raster;
pub mod reader_style;
pub mod reflow;
pub mod replace;
pub mod runtime_author;
pub mod runtimes;
pub mod search;
pub mod structure;
pub mod synctex;
pub mod templates;
#[cfg(any(test, feature = "test-support"))]
pub mod test_scratch;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
pub mod theme;
pub mod watch;
pub mod widget_approval;
pub mod widgets;

pub use compile::{
    JobRecord, JobStatus, Progress, cancel as cancel_job, poll as poll_job, run as run_job,
};
pub use fs::{
    FileStat, grant_project, grant_root, list_dir, make_dir, read_bytes, read_text, remove_path,
    rename_path, resolve_in, resolve_read, resolve_write, save, session_root, stat_path,
    trash_file, undo_trash, write_bytes,
};
pub use outputs::{
    OutputStamp, clean_outputs, engine_log, log_file, log_tail, output_pdf, output_stamp,
    outputs_fresh, outputs_of, tex_log, tex_log_file, write_engine_log,
};
pub use synctex::{ForwardHit, InverseHit, forward, inverse};

/// Where a session keeps its state (`data`) and its rebuildable outputs
/// (`cache`). Both are absolute and resolved through their existing
/// ancestors, so a path built on one compares equal to the canonical path
/// of the same place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dirs {
    data: PathBuf,
    cache: PathBuf,
}

impl Dirs {
    fn new(data: &Path, cache: &Path) -> Self {
        Self {
            data: guard::resolved(&absolute_path(data)),
            cache: guard::resolved(&absolute_path(cache)),
        }
    }

    /// `--data-dir D`: the data in `D`, the cache in `D/cache`.
    pub fn under(dir: &Path) -> Self {
        Self::new(dir, &dir.join("cache"))
    }

    /// This test process's own dirs, removed when it exits.
    #[cfg(any(test, feature = "test-support"))]
    pub fn scratch() -> Self {
        let dir = test_scratch::dir("dirs");
        Self::new(&dir.join("data"), &dir.join("cache"))
    }

    pub fn data(&self) -> &Path {
        &self.data
    }

    pub fn cache(&self) -> &Path {
        &self.cache
    }
}

/// The OS app dirs, the ones Tauri's `appDataDir()`/`appCacheDir()` name.
pub fn app_dirs() -> Dirs {
    Dirs::new(&app_dir(dirs::data_dir()), &app_dir(dirs::cache_dir()))
}

/// `data_dir` (`--data-dir`), else `MFW_DATA_DIR`, as [`Dirs::under`]; else
/// [`app_dirs`]. `MFW_CACHE_DIR` then replaces the cache alone.
pub fn os_dirs(data_dir: Option<&Path>) -> Dirs {
    let dirs = match data_dir
        .map(Path::to_path_buf)
        .or_else(|| env_path("MFW_DATA_DIR"))
    {
        Some(d) => Dirs::under(&d),
        None => app_dirs(),
    };
    match env_path("MFW_CACHE_DIR") {
        Some(cache) => Dirs::new(dirs.data(), &cache),
        None => dirs,
    }
}

/// A non-empty path from the environment, made absolute.
fn env_path(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .filter(|v| !v.is_empty())
        .map(absolute_path)
}

/// `path` against the current directory: engine spawns change directory
/// first, so a relative path given by a user would no longer resolve. The
/// path stays as given when the current directory is unreadable.
pub fn absolute_path(path: impl Into<PathBuf>) -> PathBuf {
    let path = path.into();
    std::path::absolute(&path).unwrap_or(path)
}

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
}

impl CoreConfig {
    /// [`os_dirs`] and [`EngineCfg::from_env`].
    pub fn from_env() -> Self {
        Self {
            dirs: os_dirs(None),
            engine: EngineCfg::from_env(),
        }
    }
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
        })
    }
}

struct State {
    config: CoreConfig,
    sessions: fs::Sessions,
    articles: article_shelf::Shelf,
    jobs: compile::Jobs,
    indexes: index::Indexes,
    plans: replace::Plans,
    watchers: watch::Watchers,
    queues: watch::Queues,
    owns: watch::OwnWrites,
    poster_renderer: std::sync::Mutex<Option<Arc<dyn widgets::poster::cache::PosterRenderer>>>,
    converts: reflow::convert::Running,
    converter: std::sync::Mutex<Option<Arc<dyn reflow::convert::Converter>>>,
}

impl Core {
    /// A session over `config`. Records the [`proc::Identity`] of this
    /// executable and the engine, and puts its check into the engine config
    /// (the poster child reads it there too).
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
            sessions: Default::default(),
            articles: Default::default(),
            jobs: Default::default(),
            indexes: Default::default(),
            plans: Default::default(),
            watchers: Default::default(),
            queues: Default::default(),
            owns: Default::default(),
            poster_renderer: Default::default(),
            converts: Default::default(),
            converter: Default::default(),
        }))
    }
    pub fn dirs(&self) -> &Dirs {
        &self.0.config.dirs
    }
    pub fn engine(&self) -> &EngineCfg {
        &self.0.config.engine
    }
    pub(crate) fn sessions(&self) -> &fs::Sessions {
        &self.0.sessions
    }
    pub(crate) fn articles(&self) -> &article_shelf::Shelf {
        &self.0.articles
    }
    pub(crate) fn jobs(&self) -> &compile::Jobs {
        &self.0.jobs
    }
    pub(crate) fn indexes(&self) -> &index::Indexes {
        &self.0.indexes
    }
    pub(crate) fn plans(&self) -> &replace::Plans {
        &self.0.plans
    }
    pub(crate) fn watchers(&self) -> &watch::Watchers {
        &self.0.watchers
    }
    pub(crate) fn queues(&self) -> &watch::Queues {
        &self.0.queues
    }
    pub(crate) fn owns(&self) -> &watch::OwnWrites {
        &self.0.owns
    }
    /// The poster renderer compiles use; the desktop app installs its
    /// in-process one at startup.
    pub fn set_poster_renderer(&self, r: Arc<dyn widgets::poster::cache::PosterRenderer>) {
        *self
            .0
            .poster_renderer
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(r);
    }
    pub(crate) fn poster_renderer(
        &self,
    ) -> Option<Arc<dyn widgets::poster::cache::PosterRenderer>> {
        self.0
            .poster_renderer
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
    pub(crate) fn converts(&self) -> &reflow::convert::Running {
        &self.0.converts
    }
    /// The converter exports use instead of the bundled engine: tests
    /// install one that needs no engine.
    pub fn set_converter(&self, c: Arc<dyn reflow::convert::Converter>) {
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
use std::process::Child;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// How a waited child resolved: exited (with status), killed after the
/// hang-guard timeout, or taken by cancel before the wait.
pub enum JobOutcome {
    Exited(std::process::ExitStatus),
    TimedOut,
    Cancelled,
}

/// Own a child end-to-end: block on exit, kill + reap after `timeout_secs`.
pub fn wait_for_child(mut child: Child, timeout_secs: u64) -> JobOutcome {
    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    loop {
        match child.try_wait() {
            Ok(Some(s)) => return JobOutcome::Exited(s),
            Ok(None) => {}
            Err(_) => return JobOutcome::TimedOut,
        }
        if Instant::now() >= deadline {
            // necro-allow rust/swallowed-error: killing our own child errs only on an OS failure nothing here can act on; an already-exited child returns Ok
            let _ = child.kill();
            match child.wait() {
                Ok(s) => {
                    if s.success() {
                        return JobOutcome::Exited(s);
                    }
                    return JobOutcome::TimedOut;
                }
                Err(_) => return JobOutcome::TimedOut,
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// djb2 hex (8 chars) for per-project dir sharding.
pub fn hash_root(root: &str) -> String {
    let mut h: u32 = 5381;
    for b in root.bytes() {
        h = h.wrapping_mul(33).wrapping_add(b as u32);
    }
    format!("{:08x}", h)
}

/// App-local compile-output home for one project root.
pub fn out_dir_for(base: &Path, root: &str) -> PathBuf {
    base.join("maleficium-out").join(hash_root(root))
}

const APP_ID: &str = "io.github.wahahayes.maleficium";

/// `<base>/<app id>`, else the OS tmp tree when the OS reports no base.
/// `dirs` is what Tauri's `appDataDir()`/`appCacheDir()` resolve through,
/// so core and the webview agree on every OS: XDG dirs (else `~/.local/share`,
/// `~/.cache`) on Linux, `~/Library/...` on macOS, `%APPDATA%` and
/// `%LOCALAPPDATA%` on Windows.
fn app_dir(base: Option<PathBuf>) -> PathBuf {
    base.unwrap_or_else(std::env::temp_dir).join(APP_ID)
}

/// A child process that opens no console window on Windows: the release app
/// has no console of its own, so each spawn would otherwise flash one.
pub fn quiet_command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    #[cfg_attr(
        not(windows),
        expect(unused_mut, reason = "only the Windows branch changes it")
    )]
    let mut cmd = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Entry kind for directory listings.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FileEntry {
    pub name: String,
    pub entry_type: String,
}

/// Where the engine writes for one main file: it compiles inside the file's
/// own directory, into an app-cache outdir keyed by that directory.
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

/// Names never shown in listings (build artifacts + trash).
pub fn is_hidden_name(name: &str) -> bool {
    const EXACT: &[&str] = &[".git", ".maleficium-trash", "out"];
    const SUFFIX: &[&str] = &[".aux", ".log", ".fls", ".fdb_latexmk", ".synctex.gz"];
    if EXACT.contains(&name) {
        return true;
    }
    if name.starts_with('.') && name != ".maleficium.json" && name != ".gitignore" {
        return true;
    }
    SUFFIX.iter().any(|s| name.ends_with(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_root_is_deterministic_8_hex() {
        assert_eq!(hash_root("/home/u/paper"), hash_root("/home/u/paper"));
        assert_ne!(hash_root("/home/u/other"), hash_root("/home/u/paper"));
        let h = hash_root("/home/u/paper");
        assert_eq!(h.len(), 8);
        assert!(h.chars().all(|c| c.is_ascii_hexdigit()));
        // The frontend keys main-file associations and trash by this id and
        // never rehashes (UTF-8 bytes: a UTF-16 hash gave 6ea6b60c here).
        assert_eq!(hash_root("/home/josé/thèse"), "53bf67b2");
    }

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
                .starts_with(guard::resolved(&std::env::temp_dir()))
        );
        assert_ne!(dirs.data(), dirs.cache());
    }

    #[test]
    fn a_data_dir_holds_the_cache() {
        let dirs = Dirs::under(&test_scratch::dir("under"));
        assert_eq!(dirs.cache(), dirs.data().join("cache"));
    }

    #[test]
    fn a_relative_path_is_made_absolute_against_the_current_dir() {
        let cwd = std::env::current_dir().unwrap();
        assert_eq!(
            absolute_path("bin/maleficium-engine"),
            cwd.join("bin/maleficium-engine")
        );
    }

    #[test]
    fn no_engine_names_mfw_engine() {
        let err = EngineCfg::default().require_exe().unwrap_err();
        assert!(err.contains("MFW_ENGINE"), "{err}");
    }

    #[test]
    fn hidden_names_skip_artifacts() {
        assert!(is_hidden_name(".git"));
        assert!(is_hidden_name("x.aux"));
        assert!(!is_hidden_name("main.tex"));
    }

    #[test]
    fn app_dirs_resolve_the_app_id() {
        let d = app_dirs();
        assert!(d.data().ends_with("io.github.wahahayes.maleficium"));
        assert!(d.cache().ends_with("io.github.wahahayes.maleficium"));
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
