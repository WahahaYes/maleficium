//! The Tectonic engine: what it runs with, and the one way a compile runs it.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::Dirs;
use crate::dirs::env_path;
use crate::outputs::{JobStatus, MainOutputs, Run};
use crate::proc::{self, CancelToken, ChildSpec, Ended};
use crate::tex;

/// The engine binary, the format dumps and the folder of TeX files it is
/// handed, and the stale-install check every engine child runs first (the
/// session sets it).
#[derive(Clone, Default)]
pub struct EngineCfg {
    pub exe: Option<PathBuf>,
    pub dumps: Option<PathBuf>,
    pub tex: PathBuf,
    /// `tex` is the pinned folder that Maleficium shares, not one the user
    /// named: no other is ever removed.
    pub tex_pinned: bool,
    pub precheck: Option<proc::Precheck>,
}

impl std::fmt::Debug for EngineCfg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EngineCfg")
            .field("exe", &self.exe)
            .field("dumps", &self.dumps)
            .field("tex", &self.tex)
            .field("tex_pinned", &self.tex_pinned)
            .field("precheck", &self.precheck.is_some())
            .finish()
    }
}

impl EngineCfg {
    /// `MFW_ENGINE`, else the engine beside this executable (where the
    /// bundler and tauri-build put it); `MFW_DUMPS`, else the dev tree's
    /// dumps in a debug build; `MFW_TEX`, else the pinned folder of TeX files
    /// in `local_data`.
    pub fn from_env(local_data: Option<PathBuf>) -> Self {
        let named = env_path("MFW_TEX");
        Self {
            exe: env_path("MFW_ENGINE").or_else(engine_beside_exe),
            dumps: env_path("MFW_DUMPS").or_else(dev_dumps),
            tex_pinned: named.is_none(),
            tex: named.unwrap_or_else(|| tex::pinned(local_data)),
            precheck: None,
        }
    }

    /// The engine binary, or an error saying how to name one.
    pub(crate) fn require_exe(&self) -> Result<&Path, String> {
        self.exe.as_deref().ok_or_else(|| {
            String::from("no engine beside this executable: name one with --engine or MFW_ENGINE")
        })
    }
}

fn engine_beside_exe() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let name = format!("maleficium-engine{}", std::env::consts::EXE_SUFFIX);
    Some(exe.parent()?.join(name)).filter(|p| p.is_file())
}

/// The dev tree's dumps in a debug build, where the engine has no resource
/// directory to find them in; `None` in a release build.
fn dev_dumps() -> Option<PathBuf> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let tree = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src-tauri");
    crate::guard::canonicalize(&tree.join("resources").join("dumps")).ok()
}

/// How long one engine run of a compile may take before it is killed.
pub const TIMEOUT: Duration = Duration::from_secs(120);

/// How the engine's run ended.
pub struct Ran {
    pub status: JobStatus,
    /// The lines it printed, each warning once: a paper can repeat one without end.
    pub lines: Vec<String>,
}

impl Ran {
    /// The first line that is an error. The others may quote the document.
    pub fn error(&self) -> &str {
        let is_error = |l: &&String| {
            let starts = ["error: ", "! ", "the engine "];
            starts.iter().any(|e| l.starts_with(e))
        };
        let first = self.lines.iter().find(is_error);
        first.map_or("the engine named no error", |l| l)
    }
}

/// Compiles the main file of `out` into `run` from the TeX files in the engine's
/// folder, which are there ([`tex::ensure`]).
pub fn compile(
    out: &MainOutputs,
    run: &Run,
    dirs: &Dirs,
    engine: &EngineCfg,
    cancel: &CancelToken,
    on_line: &mut dyn FnMut(&str),
) -> Result<Ran, String> {
    let cache = dirs.cache().join("maleficium-tectonic");
    std::fs::create_dir_all(&cache).map_err(|e| format!("engine cache unreachable: {e}"))?;
    let mut spec = ChildSpec::new(engine.require_exe()?, &out.dir);
    spec.args = vec![
        "compile".into(),
        (&out.main_file).into(),
        "--outdir".into(),
        (&run.folder).into(),
        "--synctex".into(),
        "--keep-logs".into(),
        "--tex".into(),
        (&engine.tex).into(),
    ];
    spec.env = vec![("TECTONIC_CACHE_DIR".into(), cache.into())];
    spec.precheck = engine.precheck.clone();
    let (mut lines, mut warned) = (Vec::new(), HashSet::new());
    let ended = proc::run(&spec, TIMEOUT, cancel, &mut |_, line| {
        on_line(line);
        if !line.starts_with("warning: ") || warned.insert(line.to_owned()) {
            lines.push(line.to_owned());
        }
    });
    let status = match ended {
        Ended::Exited(s) if s.success() => JobStatus::Success,
        // Such as an engine that Windows could not load.
        Ended::Exited(s) if lines.is_empty() => {
            return Err(format!("the engine printed nothing and ended with {s}"));
        }
        Ended::Exited(_) => JobStatus::Failed,
        Ended::TimedOut => JobStatus::TimedOut,
        Ended::Cancelled => JobStatus::Cancelled,
        Ended::SpawnFailed(e) => return Err(e),
        Ended::Updated(_) => return Err(String::from(proc::UPDATED)),
    };
    Ok(Ran { status, lines })
}
