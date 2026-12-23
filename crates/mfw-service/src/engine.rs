//! The Tectonic engine: the pinned bundle, the app-owned cache it resolves
//! into, and the one way a compile runs it and streams its output.

use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, SystemTime};

use mfw_structure::{
    self as ms, CompileLine, CompilePhase, CompileStream, LineSignal, MissingDependency,
    MissingReason,
};

use super::{EngineCfg, JobStatus, MainOutputs};
use mfw_project::Dirs;
use mfw_project::proc::{self, CancelToken, ChildSpec, Ended, Stream};

/// The bundle every compile resolves against, pinned in `pins.toml`.
pub const BUNDLE_URL: &str = env!("MFW_BUNDLE_URL");

/// SHA-256 digest `BUNDLE_URL` must resolve to, pinned in `pins.toml`.
pub const BUNDLE_DIGEST: &str = env!("MFW_BUNDLE_DIGEST");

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
pub fn resolved_digest(cache: &Path, url: &str) -> Option<String> {
    let text =
        std::fs::read_to_string(cache.join("bundles").join("hashes").join(url_key(url))).ok()?;
    let digest = text.trim();
    (!digest.is_empty()).then(|| digest.to_string())
}

/// How the cache stands against the pin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DigestCheck {
    /// The bundle was never resolved into this cache.
    Unresolved,
    Pinned,
    /// The URL now resolves to a different digest.
    Changed(String),
}

pub fn check_digest(cache: &Path) -> DigestCheck {
    match resolved_digest(cache, BUNDLE_URL) {
        None => DigestCheck::Unresolved,
        Some(d) if d == BUNDLE_DIGEST => DigestCheck::Pinned,
        Some(d) => DigestCheck::Changed(d),
    }
}

/// The cached listing of every file in the pinned bundle: one name per line,
/// ahead of its offset and length.
pub fn index_path(cache: &Path) -> PathBuf {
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
pub fn bundle_files(cache: &Path) -> Option<Arc<HashSet<String>>> {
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
pub enum CacheMode {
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

/// How a compile ended: the last engine run's status, every run's lines,
/// and the dependency it lacked. `missing` is `bundle-changed` beside an
/// otherwise clean result when the pin resolved to another digest.
pub struct Compiled {
    pub status: JobStatus,
    pub lines: Vec<CompileLine>,
    pub missing: Option<MissingDependency>,
}

impl Compiled {
    pub fn texts(&self) -> Vec<String> {
        self.lines.iter().map(|l| l.text.clone()).collect()
    }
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
    ) -> Result<(JobStatus, Vec<CompileLine>), String>
    + 'a;

/// Removes a file an earlier compile left, if it is there.
fn clear(file: &Path) {
    if let Err(e) = std::fs::remove_file(file)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        eprintln!("cannot clear {}: {e}", file.display());
    }
}

/// Dates `file` far in the past and returns the date the disk keeps: any
/// later write changes it, however coarse the disk's clock is. `None`
/// without the file.
fn backdate(file: &Path) -> Option<SystemTime> {
    let f = std::fs::File::options().write(true).open(file).ok()?;
    if let Err(e) = f.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000)) {
        eprintln!("cannot backdate {}: {e}", file.display());
    }
    f.metadata().ok()?.modified().ok()
}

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
    timeout_secs: u64,
    on_line: &mut dyn FnMut(&CompileLine),
) -> Result<Compiled, String> {
    let exe = engine.require_exe()?;
    let cache = cache_dir(dirs);
    std::fs::create_dir_all(&cache).map_err(|e| format!("engine cache unreachable: {}", e))?;
    std::fs::create_dir_all(&out.outdir).map_err(|e| format!("outdir unreachable: {}", e))?;
    // A run that stops before TeX writes its transcript must not leave the
    // last compile's warnings standing.
    clear(&super::tex_log_file(&out.outdir, &out.main_file));
    // A sidecar that reads outlives a failed run; the error of one that does
    // not read ends with the next run.
    let sidecar = crate::widgets::sidecar_file(out);
    if crate::widgets::recorded(out).is_err() {
        clear(&sidecar);
    }
    let backdated = backdate(&sidecar);
    let compiled = compile_with(&cache, on_line, &mut |mode, emit| {
        run(
            &spec(out, &cache, mode, exe, engine),
            cancel,
            timeout_secs,
            &mut *emit,
        )
    })?;
    // A good run that wrote no sidecar: the document does not load the
    // package, so the paper has no widgets.
    let untouched = std::fs::metadata(&sidecar).and_then(|m| m.modified()).ok() == backdated;
    if compiled.status == JobStatus::Success && untouched {
        clear(&sidecar);
    }
    Ok(compiled)
}

/// The status line that starts another engine run within one compile. It
/// stays in the compile's lines, so a reader of the kept log can tell the
/// runs apart.
const TRY_ONLINE: &str = "trying online:";

/// The part of a kept engine log that the compile's last engine run wrote:
/// an earlier cached-only miss retried online was superseded, and its errors
/// are not the document's.
pub fn last_attempt(log: &str) -> &str {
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
/// while the engine is tried, and the event log keeps it.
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
            JobStatus::Failed => ms::missing_dependency(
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

/// Run the engine until it exits, `timeout_secs` pass or `cancel` fires,
/// handing each line to `on_line` as it arrives.
fn run(
    spec: &ChildSpec,
    cancel: &CancelToken,
    timeout_secs: u64,
    on_line: &mut dyn FnMut(&CompileLine),
) -> Result<(JobStatus, Vec<CompileLine>), String> {
    let mut lines = Vec::new();
    let ended = proc::run(
        spec,
        Duration::from_secs(timeout_secs),
        cancel,
        &mut |stream, text| {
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
        },
    );
    let status = match ended {
        Ended::Exited(s) if s.success() => JobStatus::Success,
        Ended::Exited(s) => {
            if lines.is_empty() {
                let line = silent_exit_line(s.code());
                on_line(&line);
                lines.push(line);
            }
            JobStatus::Failed
        }
        Ended::TimedOut => JobStatus::TimedOut,
        Ended::Cancelled => JobStatus::Cancelled,
        Ended::SpawnFailed(e) => return Err(e),
        Ended::Updated(_) => return Err(String::from(proc::UPDATED)),
    };
    Ok((status, lines))
}

/// The account of an engine that failed without printing anything, such as
/// one Windows could not load. Without it the empty run reads as "nothing
/// cached and no network" (compile::failure_text).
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
        let dir = mfw_project::test_scratch::dir(&format!(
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
        let out = super::super::main_outputs(cache, Path::new("/home/u/paper/main.tex")).unwrap();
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
        runs: Vec<(JobStatus, Vec<CompileLine>)>,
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
        runs: Vec<(JobStatus, Vec<CompileLine>)>,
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
        let dir = mfw_project::test_scratch::dir(&format!("attempt-{name}"));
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
                (JobStatus::Failed, cached_only_miss("booktabs.sty")),
                (JobStatus::Failed, no_transit_attempt("booktabs.sty")),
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
        assert_eq!(c.status, JobStatus::Failed);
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
        let (modes, emitted, c) = flow(&cache, vec![(JobStatus::Failed, unreachable_bundle())]);
        assert_eq!(modes, vec![CacheMode::Online]);
        let texts: Vec<&str> = emitted.iter().map(|l| l.text.as_str()).collect();
        assert!(
            texts.iter().any(|t| t.starts_with("first compile:")),
            "{texts:?}"
        );
        assert!(texts.iter().any(|t| t.starts_with("offline:")), "{texts:?}");
        assert_eq!(c.status, JobStatus::Failed);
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
                (JobStatus::Failed, cached_only_miss("booktabs.sty")),
                (
                    JobStatus::Success,
                    vec![err_line("note: downloading booktabs.sty")],
                ),
            ],
        );
        assert_eq!(modes, vec![CacheMode::CachedOnly, CacheMode::Online]);
        assert_eq!(c.status, JobStatus::Success);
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
