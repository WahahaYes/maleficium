//! The Tectonic engine: the pinned bundle, the app-owned cache it resolves
//! into, and the one way a compile runs it and streams its output.

use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use mfw_structure::{
    self as ms, CompileLine, CompilePhase, CompileStream, LineSignal, MissingDependency,
    MissingReason,
};

use crate::Dirs;
use crate::dirs::env_path;
use crate::outputs::{MainOutputs, clear, tex_log_file};
use crate::proc::{self, CancelToken, ChildSpec, Ended, Stream};

/// The engine binary, the format dumps it is handed, and the stale-install
/// check every engine child runs first (the session sets it).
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
    /// Only what `MFW_ENGINE` and `MFW_DUMPS` name.
    pub fn named() -> Self {
        Self {
            exe: env_path("MFW_ENGINE"),
            dumps: env_path("MFW_DUMPS"),
            precheck: None,
        }
    }

    /// `MFW_ENGINE`, else the engine beside this executable (where the
    /// bundler and tauri-build put it); `MFW_DUMPS`, else the dev tree's
    /// dumps in a debug build.
    pub fn from_env() -> Self {
        let named = Self::named();
        Self {
            exe: named.exe.or_else(engine_beside_exe),
            dumps: named.dumps.or_else(dev_dumps),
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

/// The bundle every compile resolves against, pinned in `pins.toml`.
pub const BUNDLE_URL: &str = env!("MFW_BUNDLE_URL");

/// SHA-256 digest `BUNDLE_URL` must resolve to, pinned in `pins.toml`.
const BUNDLE_DIGEST: &str = env!("MFW_BUNDLE_DIGEST");

/// The engine's cache for the pinned bundle: app-owned, beside the output
/// shards, one directory per digest so its size can be reported and cleared.
pub fn cache_dir(dirs: &Dirs) -> PathBuf {
    dirs.cache().join("maleficium-tectonic").join(BUNDLE_DIGEST)
}

/// The engine's file name for a bundle URL: every byte outside
/// `[A-Za-z0-9._-]` becomes `,<decimal byte>,`.
fn url_key(url: &str) -> String {
    let mut out = String::with_capacity(url.len() + 16);
    for b in url.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_') {
            out.push(b as char);
        } else {
            out.push_str(&format!(",{},", b));
        }
    }
    out
}

/// The digest the engine recorded when it resolved `url` into `cache`, if it
/// ever did.
fn resolved_digest(cache: &Path, url: &str) -> Option<String> {
    let text =
        std::fs::read_to_string(cache.join("bundles").join("hashes").join(url_key(url))).ok()?;
    let digest = text.trim();
    (!digest.is_empty()).then(|| digest.to_string())
}

/// How the cache stands against the pin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DigestCheck {
    /// The bundle was never resolved into this cache.
    Unresolved,
    Pinned,
    /// The URL now resolves to a different digest.
    Changed(String),
}

pub(crate) fn check_digest(cache: &Path) -> DigestCheck {
    match resolved_digest(cache, BUNDLE_URL) {
        None => DigestCheck::Unresolved,
        Some(d) if d == BUNDLE_DIGEST => DigestCheck::Pinned,
        Some(d) => DigestCheck::Changed(d),
    }
}

/// The cached listing of every file in the pinned bundle: one name per line,
/// ahead of its offset and length.
fn index_path(cache: &Path) -> PathBuf {
    cache
        .join("bundles")
        .join("data")
        .join(format!("{BUNDLE_DIGEST}.index"))
}

/// One index file version (path, size, mtime) and the names it lists.
type IndexMemo = (
    (PathBuf, u64, Option<std::time::SystemTime>),
    Arc<HashSet<String>>,
);
static INDEX: OnceLock<Mutex<Option<IndexMemo>>> = OnceLock::new();

/// The names in the cached bundle index, read once per index file version;
/// `None` until the bundle has been resolved.
pub(crate) fn bundle_files(cache: &Path) -> Option<Arc<HashSet<String>>> {
    let path = index_path(cache);
    let meta = std::fs::metadata(&path).ok()?;
    let key = (path.clone(), meta.len(), meta.modified().ok());
    let mut memo = INDEX
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some((k, names)) = memo.as_ref()
        && *k == key
    {
        return Some(names.clone());
    }
    let text = std::fs::read_to_string(&path).ok()?;
    let names: Arc<HashSet<String>> = Arc::new(
        text.lines()
            .filter_map(|l| l.split(' ').next())
            .filter(|n| !n.is_empty())
            .map(str::to_string)
            .collect(),
    );
    *memo = Some((key, names.clone()));
    Some(names)
}

/// Whether the engine may fetch: `CachedOnly` passes `-C`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CacheMode {
    CachedOnly,
    Online,
}

/// The engine's run for one main file.
fn spec(
    out: &MainOutputs,
    cache: &Path,
    mode: CacheMode,
    exe: &Path,
    engine: &EngineCfg,
) -> ChildSpec {
    let mut spec = ChildSpec::new(exe, &out.dir);
    spec.args = vec![
        "compile".into(),
        (&out.main_file).into(),
        "--outdir".into(),
        (&out.outdir).into(),
    ];
    spec.args
        .extend(["--synctex", "--keep-logs", "-b", BUNDLE_URL].map(OsString::from));
    if mode == CacheMode::CachedOnly {
        spec.args.push("-C".into());
    }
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

/// How a compile ended: the last engine run's status, every run's lines,
/// and the dependency it lacked. `missing` is `bundle-changed` beside an
/// otherwise clean result when the pin resolved to another digest.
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

/// The failure message: the first 500 bytes of the last run's stderr, or
/// the flow's own account when it stopped before spawning. A missing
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
                 which compiles from the bundle alone",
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
    if c.lines.is_empty() {
        return String::from("no TeX support files are cached yet and there is no network");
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

fn status_line(text: String) -> CompileLine {
    CompileLine {
        stream: CompileStream::Status,
        text,
        signal: None,
    }
}

/// One engine run inside the flow: its mode, each line as it arrives,
/// and how it ended.
type RunOne<'a> = dyn for<'e> FnMut(
        CacheMode,
        &'e mut dyn FnMut(&CompileLine),
    ) -> Result<(Ending, Vec<CompileLine>), String>
    + 'a;

/// Compile trying the network whenever the cache cannot answer: with
/// nothing resolved, compile online at once; otherwise compile from the
/// cache alone and fetch what it lacks with one online rerun. A file the
/// bundle does not carry stops without fetching. An online attempt the
/// engine blames on the network reads as offline.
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
    // A run that stops before TeX writes its transcript must not leave the
    // last compile's warnings standing.
    clear(&tex_log_file(&out.outdir, &out.main_file));
    compile_with(&cache, on_line, &mut |mode, emit| {
        run(
            &spec(out, &cache, mode, exe, engine),
            TIMEOUT,
            cancel,
            &mut *emit,
        )
    })
}

/// The status line that starts another engine run within one compile. It
/// stays in the compile's lines, so a reader of the kept log can tell the
/// runs apart.
const TRY_ONLINE: &str = "trying online:";

/// The part of a kept engine log that the compile's last engine run wrote:
/// an earlier cached-only miss retried online was superseded, and its errors
/// are not the document's.
pub(crate) fn last_attempt(log: &str) -> &str {
    let mut start = 0;
    let mut at = 0;
    for line in log.split_inclusive('\n') {
        at += line.len();
        if line.starts_with(TRY_ONLINE) {
            start = at;
        }
    }
    &log[start..]
}

/// A status line carrying the online attempt: the status bar shows it
/// while the engine is tried, and the job's lines keep it.
fn attempt_line(text: String) -> CompileLine {
    CompileLine {
        signal: Some(LineSignal::Phase {
            phase: CompilePhase::Connect,
            detail: None,
        }),
        ..status_line(text)
    }
}

/// The flow over an injected engine run: the product path passes the
/// spawn, tests script it. Every run's lines join the report; only the
/// last run decides the outcome.
fn compile_with(
    cache: &Path,
    on_line: &mut dyn FnMut(&CompileLine),
    run_one: &mut RunOne<'_>,
) -> Result<Compiled, String> {
    let mut mode = CacheMode::CachedOnly;
    let mut every_line: Vec<CompileLine> = Vec::new();
    if check_digest(cache) == DigestCheck::Unresolved {
        on_line(&CompileLine {
            signal: Some(LineSignal::Phase {
                phase: CompilePhase::FirstCompile,
                detail: None,
            }),
            ..status_line(String::from("first compile: downloading TeX support files"))
        });
        mode = CacheMode::Online;
    }
    loop {
        let (status, lines) = run_one(mode, on_line)?;
        every_line.extend(lines.iter().cloned());
        let in_bundle = |f: &str| bundle_files(cache).is_none_or(|names| names.contains(f));
        let mut missing = match status {
            Ending::Failed => ms::missing_dependency(
                &lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(),
                false,
                &in_bundle,
            ),
            _ => None,
        };
        let refetch = matches!(
            missing.as_ref().map(|m| m.reason),
            Some(MissingReason::NotCached | MissingReason::CacheEmpty)
        );
        if mode == CacheMode::CachedOnly && refetch {
            let what = missing
                .as_ref()
                .and_then(|m| m.file.clone())
                .unwrap_or_else(|| String::from("TeX support files"));
            let line = attempt_line(format!("{TRY_ONLINE} fetching {what}"));
            on_line(&line);
            every_line.push(line);
            mode = CacheMode::Online;
            continue;
        }
        let unreachable = missing.as_ref().is_some_and(|m| {
            matches!(
                m.reason,
                MissingReason::BundleUnreachable | MissingReason::FetchFailed
            )
        });
        if mode == CacheMode::Online && unreachable {
            on_line(&status_line(String::from(
                "offline: the online attempt failed",
            )));
            missing = missing.map(ms::offline_reading);
        }
        if missing.is_none()
            && let DigestCheck::Changed(d) = check_digest(cache)
        {
            on_line(&status_line(format!(
                "TeX bundle changed: {BUNDLE_URL} now resolves to {d}"
            )));
            missing = Some(MissingDependency {
                file: None,
                reason: MissingReason::BundleChanged,
            });
        }
        return Ok(Compiled {
            status,
            lines: every_line,
            missing,
        });
    }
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
/// one Windows could not load. Without it the empty run reads as "nothing
/// cached and no network" ([`failure_text`]).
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
        let dir = scratch_cache("hang");
        let script = r#"{"compile": [{"out": "started"}, {"hang": "pipes-open"}]}"#;
        std::fs::write(dir.join("fake-engine.jsonl"), script).unwrap();
        let out = crate::outputs::main_outputs(&dir, &dir.join("main.tex")).unwrap();
        let (engine, t) = (crate::testing::fake_engine_cfg(), std::time::Instant::now());
        let exe = engine.require_exe().unwrap();
        let spec = spec(&out, &dir, CacheMode::CachedOnly, exe, &engine);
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
    fn url_key_matches_the_engine_cache_layout() {
        assert_eq!(
            url_key(BUNDLE_URL),
            "https,58,,47,,47,data1b.fullyjustified.net,47,tlextras-2022.0r0.tar"
        );
    }

    #[test]
    fn cache_is_app_owned_and_keyed_by_digest() {
        let dirs = Dirs::under(Path::new("/d"));
        let c = cache_dir(&dirs);
        assert!(c.starts_with(dirs.cache()));
        assert!(c.ends_with(format!("maleficium-tectonic/{BUNDLE_DIGEST}")));
    }

    fn cache_with(digest: Option<&str>) -> PathBuf {
        let dir = crate::test_scratch::dir(&format!(
            "engine-{}",
            digest.unwrap_or("none").get(..8).unwrap_or("none")
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let hashes = dir.join("bundles").join("hashes");
        std::fs::create_dir_all(&hashes).unwrap();
        if let Some(d) = digest {
            std::fs::write(hashes.join(url_key(BUNDLE_URL)), format!("{d}\n")).unwrap();
        }
        dir
    }

    #[test]
    fn digest_check_reads_what_the_engine_resolved() {
        assert_eq!(check_digest(&cache_with(None)), DigestCheck::Unresolved);
        assert_eq!(
            check_digest(&cache_with(Some(BUNDLE_DIGEST))),
            DigestCheck::Pinned
        );
        let other = "0".repeat(64);
        assert_eq!(
            check_digest(&cache_with(Some(&other))),
            DigestCheck::Changed(other)
        );
    }

    #[test]
    fn spec_pins_the_bundle_and_the_cache() {
        let cache = Path::new("/c");
        let out = crate::outputs::main_outputs(cache, Path::new("/home/u/paper/main.tex")).unwrap();
        let exe = Path::new("/e/maleficium-engine");
        for (mode, cached_only) in [(CacheMode::CachedOnly, true), (CacheMode::Online, false)] {
            let spec = spec(&out, cache, mode, exe, &EngineCfg::default());
            assert_eq!(spec.program, exe);
            let b = spec.args.iter().position(|a| a == "-b").unwrap();
            assert_eq!(spec.args[b + 1], BUNDLE_URL);
            assert_eq!(spec.args.iter().any(|a| a == "-C"), cached_only);
            assert_eq!(
                spec.env,
                [("TECTONIC_CACHE_DIR".into(), cache.as_os_str().to_owned())]
            );
            assert_eq!(spec.cwd, Path::new("/home/u/paper"));
        }
    }

    fn err_line(text: &str) -> CompileLine {
        CompileLine {
            stream: CompileStream::Stderr,
            text: text.to_string(),
            signal: None,
        }
    }

    fn cached_only_miss(file: &str) -> Vec<CompileLine> {
        let texts = [
            "note: \"version 2\" Tectonic command-line interface activated".to_string(),
            "note: using only cached resource files".to_string(),
            "note: Running TeX ...".to_string(),
            format!("error: main.tex:3: ! LaTeX Error: File `{file}' not found."),
        ];
        texts.iter().map(|s| err_line(s)).collect()
    }

    /// A route without transit: the machine dials, nothing answers. The
    /// engine retries, then reports the fetch it could not make.
    fn no_transit_attempt(file: &str) -> Vec<CompileLine> {
        let texts = [
            "note: Running TeX ...".to_string(),
            format!("warning: failure fetching \"{file}\" from network (1/3)"),
            "caused by: error sending request for url (https://data1b.fullyjustified.net/tlextras-2022.0r0.tar)".to_string(),
            "caused by: dns error: failed to lookup address information".to_string(),
            format!("warning: failure fetching \"{file}\" from network (2/3)"),
            format!("warning: open of input {file} failed"),
            format!(
                "caused by: failed to download \"{file}\"; please check your network connection."
            ),
            format!("error: main.tex:3: ! LaTeX Error: File `{file}' not found."),
        ];
        texts.iter().map(|s| err_line(s)).collect()
    }

    fn unreachable_bundle() -> Vec<CompileLine> {
        [
            "note: \"version 2\" Tectonic command-line interface activated",
            "error: this bundle isn't cached, and we couldn't get it from the internet. Error: error sending request for url (https://data1b.fullyjustified.net/tlextras-2022.0r0.tar.index.gz)",
        ]
        .into_iter()
        .map(err_line)
        .collect()
    }

    /// A scripted engine: each run streams its lines, then ends as told.
    fn scripted(
        runs: Vec<(Ending, Vec<CompileLine>)>,
        seen: &Mutex<Vec<CacheMode>>,
    ) -> Box<RunOne<'_>> {
        let mut runs = runs;
        runs.reverse();
        Box::new(move |mode, emit| {
            seen.lock().unwrap().push(mode);
            let (status, lines) = runs.pop().expect("more runs than scripted");
            for l in &lines {
                emit(l);
            }
            Ok((status, lines))
        })
    }

    fn flow(
        cache: &Path,
        runs: Vec<(Ending, Vec<CompileLine>)>,
    ) -> (Vec<CacheMode>, Vec<CompileLine>, Compiled) {
        let seen = Mutex::new(Vec::new());
        let mut emitted = Vec::new();
        let c = compile_with(
            cache,
            &mut |l| emitted.push(l.clone()),
            &mut scripted(runs, &seen),
        )
        .unwrap();
        let modes = seen.lock().unwrap().clone();
        (modes, emitted, c)
    }

    fn scratch_cache(name: &str) -> PathBuf {
        let dir = crate::test_scratch::dir(&format!("attempt-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn resolved_cache(name: &str) -> PathBuf {
        let dir = scratch_cache(name);
        let hashes = dir.join("bundles").join("hashes");
        std::fs::create_dir_all(&hashes).unwrap();
        std::fs::write(
            hashes.join(url_key(BUNDLE_URL)),
            format!("{BUNDLE_DIGEST}\n"),
        )
        .unwrap();
        dir
    }

    #[test]
    fn a_cached_only_miss_is_tried_online_then_read_as_not_cached() {
        let cache = resolved_cache("refetch");
        let (modes, emitted, c) = flow(
            &cache,
            vec![
                (Ending::Failed, cached_only_miss("booktabs.sty")),
                (Ending::Failed, no_transit_attempt("booktabs.sty")),
            ],
        );
        assert_eq!(modes, vec![CacheMode::CachedOnly, CacheMode::Online]);
        let texts: Vec<&str> = emitted.iter().map(|l| l.text.as_str()).collect();
        let attempt = texts
            .iter()
            .position(|t| t.starts_with("trying online:"))
            .expect("an attempt state before the fallback");
        let fallback = texts
            .iter()
            .position(|t| t.starts_with("offline:"))
            .expect("a fallback state after the attempt");
        assert!(attempt < fallback, "{texts:?}");
        assert!(matches!(
            emitted[attempt].signal,
            Some(LineSignal::Phase {
                phase: CompilePhase::Connect,
                detail: None
            })
        ));
        assert_eq!(c.status, Ending::Failed);
        assert_eq!(
            c.missing,
            Some(MissingDependency {
                file: Some("booktabs.sty".into()),
                reason: MissingReason::NotCached,
            })
        );
    }

    #[test]
    fn an_empty_cache_is_tried_online_then_read_as_cache_empty() {
        let cache = scratch_cache("empty");
        assert_eq!(check_digest(&cache), DigestCheck::Unresolved);
        let (modes, emitted, c) = flow(&cache, vec![(Ending::Failed, unreachable_bundle())]);
        assert_eq!(modes, vec![CacheMode::Online]);
        let texts: Vec<&str> = emitted.iter().map(|l| l.text.as_str()).collect();
        assert!(
            texts.iter().any(|t| t.starts_with("first compile:")),
            "{texts:?}"
        );
        assert!(texts.iter().any(|t| t.starts_with("offline:")), "{texts:?}");
        assert_eq!(c.status, Ending::Failed);
        assert_eq!(
            c.missing,
            Some(MissingDependency {
                file: None,
                reason: MissingReason::CacheEmpty,
            })
        );
    }

    #[test]
    fn a_recovered_fetch_is_a_success() {
        let cache = resolved_cache("recover");
        let (modes, _, c) = flow(
            &cache,
            vec![
                (Ending::Failed, cached_only_miss("booktabs.sty")),
                (
                    Ending::Success,
                    vec![err_line("note: downloading booktabs.sty")],
                ),
            ],
        );
        assert_eq!(modes, vec![CacheMode::CachedOnly, CacheMode::Online]);
        assert_eq!(c.status, Ending::Success);
        assert_eq!(c.missing, None);
        // The kept lines mark the retry, so the log's last run is the online
        // one alone: the superseded miss is not the document's error.
        let kept = c.texts().join("\n");
        assert_eq!(last_attempt(&kept), "note: downloading booktabs.sty");
    }

    #[test]
    fn last_attempt_is_the_log_after_the_last_rerun() {
        let log =
            "error: a\ntrying online: fetching x\nerror: b\ntrying online: fetching y\nnote: c";
        assert_eq!(last_attempt(log), "note: c");
        assert_eq!(last_attempt("note: one run"), "note: one run");
        assert_eq!(last_attempt("error: a\ntrying online: fetching x"), "");
    }
}
