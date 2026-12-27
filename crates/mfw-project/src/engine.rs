//! The Tectonic engine: what it runs with, and the one way a compile runs it
//! and streams its output.

use std::path::{Path, PathBuf};
use std::time::Duration;

use mfw_structure::{self as ms, CompileLine, CompileStream, MissingDependency};

use crate::Dirs;
use crate::dirs::env_path;
use crate::outputs::MainOutputs;
use crate::proc::{self, CancelToken, ChildSpec, Ended, Stream};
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
    pub fn require_exe(&self) -> Result<&Path, String> {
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

/// Where the engine keeps the LaTeX format it builds from the TeX files.
fn cache_dir(dirs: &Dirs) -> PathBuf {
    dirs.cache().join("maleficium-tectonic")
}

/// The engine's run for one main file.
fn spec(out: &MainOutputs, cache: &Path, exe: &Path, engine: &EngineCfg) -> ChildSpec {
    let mut spec = ChildSpec::new(exe, &out.dir);
    spec.args = vec![
        "compile".into(),
        (&out.main_file).into(),
        "--outdir".into(),
        (&out.outdir).into(),
        "--synctex".into(),
        "--keep-logs".into(),
        "--tex".into(),
        (&engine.tex).into(),
    ];
    spec.env = vec![("TECTONIC_CACHE_DIR".into(), cache.into())];
    spec.precheck = engine.precheck.clone();
    spec
}

/// How the engine's run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    Success,
    Failed,
    TimedOut,
    Cancelled,
}

/// How a compile ended, its lines, and the dependency it lacked.
pub struct Compiled {
    pub status: Ending,
    pub lines: Vec<CompileLine>,
    pub missing: Option<MissingDependency>,
}

impl Compiled {
    pub fn texts(&self) -> Vec<String> {
        self.lines.iter().map(|l| l.text.clone()).collect()
    }

    fn stderr(&self) -> impl Iterator<Item = &str> {
        let of_stderr = |l: &&CompileLine| l.stream == CompileStream::Stderr;
        self.lines.iter().filter(of_stderr).map(|l| l.text.as_str())
    }

    /// The first line of the engine's stderr that is an error. The others may
    /// quote the document.
    pub fn error_line(&self) -> &str {
        self.stderr()
            .find(|l| is_error(l))
            .unwrap_or("the engine named no error")
    }

    /// What a failed engine said: 500 bytes of its stderr, from the first error
    /// if it names one, or, with nothing there, that it named no error.
    pub fn failure_text(&self) -> String {
        let lines: Vec<_> = self.stderr().collect();
        let from = lines.iter().position(|l| is_error(l)).unwrap_or(0);
        let mut text = lines[from..].join("\n");
        if text.is_empty() {
            return self.error_line().to_owned();
        }
        let mut end = 500.min(text.len());
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text
    }
}

/// Whether a line of the engine's stderr is an error.
fn is_error(line: &str) -> bool {
    ["error: ", "! ", "the engine "]
        .iter()
        .any(|e| line.starts_with(e))
}

/// Compiles from the TeX files in the engine's folder, which are there
/// ([`tex::ensure`]).
pub fn compile(
    out: &MainOutputs,
    dirs: &Dirs,
    engine: &EngineCfg,
    cancel: &CancelToken,
    on_line: &mut dyn FnMut(&CompileLine),
) -> Result<Compiled, String> {
    let exe = engine.require_exe()?;
    let cache = cache_dir(dirs);
    std::fs::create_dir_all(&cache).map_err(|e| format!("engine cache unreachable: {}", e))?;
    std::fs::create_dir_all(&out.outdir).map_err(|e| format!("outdir unreachable: {}", e))?;
    let (status, lines) = run(&spec(out, &cache, exe, engine), TIMEOUT, cancel, on_line)?;
    let texts: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
    let missing = ms::missing_dependency(&texts, status != Ending::Failed, &|f| {
        !tex::lacks(&engine.tex, f)
    });
    Ok(Compiled {
        status,
        lines,
        missing,
    })
}

/// Run the engine until it exits, `deadline` passes or `cancel` fires,
/// handing each line to `on_line` as it arrives.
fn run(
    spec: &ChildSpec,
    deadline: Duration,
    cancel: &CancelToken,
    on_line: &mut dyn FnMut(&CompileLine),
) -> Result<(Ending, Vec<CompileLine>), String> {
    let mut lines = Vec::new();
    let ended = proc::run(spec, deadline, cancel, &mut |stream, text| {
        let line = CompileLine {
            stream: match stream {
                Stream::Stdout => CompileStream::Stdout,
                Stream::Stderr => CompileStream::Stderr,
            },
            text: text.to_string(),
            signal: ms::line_signal(text),
        };
        on_line(&line);
        lines.push(line);
    });
    let status = match ended {
        Ended::Exited(s) if s.success() => Ending::Success,
        Ended::Exited(s) => {
            if lines.is_empty() {
                let line = silent_exit_line(s.code());
                on_line(&line);
                lines.push(line);
            }
            Ending::Failed
        }
        Ended::TimedOut => Ending::TimedOut,
        Ended::Cancelled => Ending::Cancelled,
        Ended::SpawnFailed(e) => return Err(e),
        Ended::Updated(_) => return Err(String::from(proc::UPDATED)),
    };
    Ok((status, lines))
}

/// The account of an engine that failed without printing anything, such as
/// one Windows could not load, for [`Compiled::failure_text`] to show.
fn silent_exit_line(code: Option<i32>) -> CompileLine {
    let text = match code {
        // NTSTATUS codes read in hex; 0xC0000135 is STATUS_DLL_NOT_FOUND.
        Some(c) if cfg!(windows) && c < 0 => {
            let hint = if c as u32 == 0xC000_0135 {
                ": a DLL it needs is missing"
            } else {
                ""
            };
            format!(
                "the engine exited with {:#010X} and printed nothing{hint}",
                c as u32
            )
        }
        Some(c) => format!("the engine exited with code {c} and printed nothing"),
        None => String::from("the engine was killed by a signal and printed nothing"),
    };
    CompileLine {
        stream: CompileStream::Stderr,
        text,
        signal: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn a_missing_dll_is_named_on_windows() {
        let text = silent_exit_line(Some(0xC000_0135_u32 as i32)).text;
        assert_eq!(
            text,
            "the engine exited with 0xC0000135 and printed nothing: a DLL it needs is missing"
        );
    }

    /// The deadline runs from the spawn: an engine that hangs with its output
    /// open is killed too.
    #[test]
    fn an_engine_hanging_with_its_output_open_times_out() {
        let dir = crate::test_scratch::dir("engine-hang");
        std::fs::create_dir_all(&dir).unwrap();
        let script = r#"{"compile": [{"out": "started"}, {"hang": "pipes-open"}]}"#;
        std::fs::write(dir.join("fake-engine.jsonl"), script).unwrap();
        let out = crate::outputs::main_outputs(&dir, &dir.join("main.tex")).unwrap();
        let (engine, t) = (crate::testing::fake_engine_cfg(), std::time::Instant::now());
        let exe = engine.require_exe().unwrap();
        let spec = spec(&out, &dir, exe, &engine);
        let deadline = Duration::from_secs(1);
        let (ending, lines) = run(&spec, deadline, &CancelToken::new(), &mut |_| {}).unwrap();
        assert_eq!((ending, lines.len()), (Ending::TimedOut, 1));
        assert!(t.elapsed().as_secs() < 5);
    }

    #[test]
    fn no_engine_names_mfw_engine() {
        let err = EngineCfg::default().require_exe().unwrap_err();
        assert!(err.contains("MFW_ENGINE"), "{err}");
    }

    #[test]
    fn a_debug_build_gets_the_dev_dumps_wherever_its_engine_sits() {
        // The dev app's engine is the copy beside target/debug, not the one
        // in src-tauri/binaries: the dumps must not depend on where it is.
        let tree = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src-tauri");
        if tree.join("resources").join("dumps").is_dir() {
            let d = dev_dumps().expect("a debug build passes the dev dumps");
            assert!(d.ends_with("resources/dumps") && d.is_dir());
        }
        assert_eq!(dev_dumps().is_none(), !cfg!(debug_assertions));
    }

    #[test]
    fn a_run_reads_the_tex_folder_and_keeps_its_format_in_the_cache() {
        let cache = Path::new("/c");
        let out = crate::outputs::main_outputs(cache, Path::new("/home/u/paper/main.tex")).unwrap();
        let exe = Path::new("/e/maleficium-engine");
        let engine = EngineCfg {
            tex: PathBuf::from("/t"),
            ..Default::default()
        };
        let spec = spec(&out, cache, exe, &engine);
        assert_eq!(spec.program, exe);
        assert_eq!(spec.args[..3], ["compile", "main.tex", "--outdir"]);
        assert_eq!(spec.args[4..], ["--synctex", "--keep-logs", "--tex", "/t"]);
        assert_eq!(
            spec.env,
            [("TECTONIC_CACHE_DIR".into(), cache.as_os_str().to_owned())]
        );
        assert_eq!(spec.cwd, Path::new("/home/u/paper"));
    }
}
