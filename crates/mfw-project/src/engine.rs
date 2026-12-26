//! The Tectonic engine: what it runs with, and the one way a compile runs it
//! and streams its output.

use std::path::{Path, PathBuf};
use std::time::Duration;

use mfw_structure::{self as ms, CompileLine, CompileStream, MissingDependency, MissingReason};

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
    /// Held by each run that reads `tex`.
    pub tex_use: tex::Use,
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
            tex_use: tex::Use::default(),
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
}

/// What a failure message starts with when the engine's stderr follows.
pub const FAILED: &str = "bundled tectonic failed: ";

/// The failure message: the first 500 bytes of the engine's stderr. A missing
/// external tool is named instead: the engine's own "No such file or
/// directory" reads as if the engine itself were missing.
pub fn failure_text(c: &Compiled) -> String {
    if let Some(MissingDependency {
        file: Some(tool),
        reason: MissingReason::ExternalTool,
    }) = &c.missing
    {
        return if tool == "biber" {
            String::from(
                "biber is not installed: this document's biblatex uses the biber backend. \
                 Install biber, or load biblatex with \\usepackage[backend=bibtex]{biblatex}, \
                 which needs no other program",
            )
        } else {
            format!(
                "{tool} is not installed: the engine runs it to finish this document. Install {tool} and compile again"
            )
        };
    }
    if let Some(MissingDependency {
        file: Some(file),
        reason: MissingReason::NotInBundle,
    }) = &c.missing
        && (file.ends_with(".sty") || file.ends_with(".cls"))
    {
        return ms::missing_package_text(file);
    }
    let tail = c
        .lines
        .iter()
        .filter(|l| l.stream == CompileStream::Stderr)
        .map(|l| l.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let mut end = 500.min(tail.len());
    while !tail.is_char_boundary(end) {
        end -= 1;
    }
    format!("{FAILED}{}", &tail[..end])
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
/// one Windows could not load, for [`failure_text`] to show.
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

    fn failed(missing: Option<MissingDependency>) -> Compiled {
        Compiled {
            status: Ending::Failed,
            lines: vec![CompileLine {
                stream: CompileStream::Stderr,
                text: String::from("error: No such file or directory (os error 2)"),
                signal: None,
            }],
            missing,
        }
    }

    fn tool(name: &str) -> Option<MissingDependency> {
        Some(MissingDependency {
            file: Some(name.into()),
            reason: MissingReason::ExternalTool,
        })
    }

    fn not_in_bundle(file: &str) -> Option<MissingDependency> {
        Some(MissingDependency {
            file: Some(file.into()),
            reason: MissingReason::NotInBundle,
        })
    }

    #[test]
    fn a_failure_names_what_is_missing_or_keeps_the_engine_stderr() {
        let biber = failure_text(&failed(tool("biber")));
        assert!(biber.starts_with("biber is not installed"), "{biber}");
        assert!(biber.contains("\\usepackage[backend=bibtex]{biblatex}"));
        assert!(!biber.contains("bundled tectonic failed"), "{biber}");
        let xindy = failure_text(&failed(tool("xindy")));
        assert!(xindy.starts_with("xindy is not installed"), "{xindy}");
        assert_eq!(
            failure_text(&failed(None)),
            "bundled tectonic failed: error: No such file or directory (os error 2)"
        );
        for file in ["maleficium-interactive.sty", "myclass.cls"] {
            assert_eq!(
                failure_text(&failed(not_in_bundle(file))),
                format!(
                    "{file} is not in the TeX bundle: add it to your project folder next to your main file."
                )
            );
        }
        // Other support files the bundle lacks keep the engine's own text.
        let text = failure_text(&failed(not_in_bundle("nofont.tfm")));
        assert!(text.starts_with("bundled tectonic failed"), "{text}");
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
