//! Engine outputs of one main file of a project, named by its root-relative
//! path. They live in the app's cache, never in the project.

use crate::proc::CancelToken;
use crate::{Project, RootId};
use typed_path::Utf8UnixPath;

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use ts_rs::TS;

/// Where the engine writes for the main files in the folder at `dir`, a
/// canonical path.
pub fn out_dir_for(base: &Path, dir: &Path) -> PathBuf {
    base.join("maleficium-out")
        .join(RootId::of(dir).to_string())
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

impl MainOutputs {
    /// The main file's canonical path.
    pub fn main(&self) -> PathBuf {
        self.dir.join(&self.main_file)
    }

    /// The outputs of a run of the engine that has not ended, in a folder of
    /// their own inside the outdir: [`place`] moves them out of it.
    pub fn staged(&self) -> Self {
        Self {
            outdir: self.outdir.join(format!("{}.new", self.main_file)),
            ..self.clone()
        }
    }
}

/// Removes the folder of `staged` with all that is in it, such as what a run
/// left that was killed with the app.
pub fn unstage(staged: &MainOutputs) -> Result<(), String> {
    match std::fs::remove_dir_all(&staged.outdir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("cannot clear {}: {e}", staged.outdir.display()))
        }
        _ => Ok(()),
    }
}

/// Moves what a run left in `staged` over the outputs in `out`: every file of a
/// run that ended well (`whole`), the pdf ahead of what belongs to it, so that
/// a pdf that cannot be replaced keeps its own. Of any other run, only TeX's
/// transcript. A transcript goes with the next run, whether that left one or
/// not. The caller holds the outputs' [`lock`].
pub fn place(staged: &MainOutputs, out: &MainOutputs, whole: bool) -> Result<(), String> {
    let log = tex_log_file(&out.outdir, &out.main_file);
    clear(&log)?;
    let failed = |e| format!("cannot list {}: {e}", staged.outdir.display());
    let entries = match std::fs::read_dir(&staged.outdir) {
        // The engine did not start.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        entries => entries.map_err(failed)?,
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry.map_err(failed)?;
        let to = out.outdir.join(entry.file_name());
        if entry.file_type().map_err(failed)?.is_file() && (whole || to == log) {
            files.push(to);
        }
    }
    let pdf = out.outdir.join(&out.pdf_name);
    files.sort_by_key(|to| (*to != log, *to != pdf));
    for to in files {
        let name = to.file_name().unwrap_or_default();
        std::fs::rename(staged.outdir.join(name), &to).map_err(|e| {
            format!(
                "cannot replace {}: {e}. Close it in other programs, then compile again",
                to.display()
            )
        })?;
    }
    // necro-allow rust/swallowed-error: the next run clears one that stays, or fails
    let _ = unstage(staged);
    Ok(())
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
        outdir: out_dir_for(cache, &dir),
        pdf_name: format!("{}.pdf", stem),
        dir,
        main_file,
    })
}

/// Resolve a main file inside the root and derive where its outputs live.
pub fn outputs_of(p: &Project, main_rel: &Utf8UnixPath) -> Result<MainOutputs, String> {
    let main = crate::fs::resolve_in(p, main_rel.as_str())?;
    if !main.is_file() {
        return Err(format!("not a file: {}", main_rel));
    }
    main_outputs(p.dirs.cache(), &main)
}

/// Where one main file's engine log lives: the engine's console output
/// (`error:`/`warning: file:line:` records plus the TeX transcript on
/// failure), written by the compile paths.
pub fn log_file(outdir: &Path, main_file: &str) -> PathBuf {
    let stem = main_file.strip_suffix(".tex").unwrap_or(main_file);
    outdir.join(format!("{}.engine.log", stem))
}

/// TeX's own transcript of the last pass (the engine runs with
/// `--keep-logs`): the only record of warnings such as undefined references,
/// which never reach the console of a successful compile.
pub(crate) fn tex_log_file(outdir: &Path, main_file: &str) -> PathBuf {
    let stem = main_file.strip_suffix(".tex").unwrap_or(main_file);
    outdir.join(format!("{}.log", stem))
}

fn log_path(o: &MainOutputs) -> PathBuf {
    log_file(&o.outdir, &o.main_file)
}

/// Keep a finished run's console output as the engine log.
pub fn write_engine_log(o: &MainOutputs, lines: &[String]) -> Result<(), String> {
    let log = log_path(o);
    std::fs::write(&log, lines.join("\n"))
        .map_err(|e| format!("engine log not kept at {}: {e}", log.display()))
}

/// TeX's transcript of the last compile, empty when it left none.
pub fn tex_log(p: &Project, main_rel: &Utf8UnixPath) -> Result<String, String> {
    let o = outputs_of(p, main_rel)?;
    Ok(std::fs::read_to_string(tex_log_file(&o.outdir, &o.main_file)).unwrap_or_default())
}

/// The full engine log of the last compile.
pub(crate) fn engine_log(p: &Project, main_rel: &Utf8UnixPath) -> Result<String, String> {
    let o = outputs_of(p, main_rel)?;
    std::fs::read_to_string(log_path(&o)).map_err(|e| format!("log unavailable: {}", e))
}

/// The last `max_lines` lines of the engine log.
pub fn log_tail(p: &Project, main_rel: &Utf8UnixPath, max_lines: usize) -> Result<String, String> {
    let text = engine_log(p, main_rel)?;
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(max_lines.max(1));
    Ok(lines[start..].join("\n"))
}

/// Where the main file's pdf is, and when and how large it was last
/// written: whoever compiled it (this app, an agent over MCP) changes it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OutputStamp {
    pub path: String,
    pub mtime_ms: u64,
    pub bytes: u64,
}

/// The pdf's stamp, or `None` when no compile has left one.
pub fn output_stamp(o: &MainOutputs) -> Result<Option<OutputStamp>, String> {
    let pdf = o.outdir.join(&o.pdf_name);
    let Ok(meta) = std::fs::metadata(&pdf) else {
        return Ok(None);
    };
    Ok(Some(OutputStamp {
        path: crate::fs::path_url(&pdf)?,
        mtime_ms: crate::fs::mtime_ms(&meta),
        bytes: meta.len(),
    }))
}

/// Why there is no pdf of `main_rel` to read.
pub fn no_pdf(main_rel: &Utf8UnixPath) -> String {
    format!("{main_rel} has no compiled pdf: compile it first")
}

/// The main file's compiled pdf, for a viewer; an error before any compile
/// left one.
pub fn output_pdf_bytes(p: &Project, main_rel: &Utf8UnixPath) -> Result<Vec<u8>, String> {
    let o = outputs_of(p, main_rel)?;
    Ok(read_pdf(&o, main_rel)?.0)
}

/// The compiled pdf of `main_rel` in `o`, and when it was written, where the
/// platform tells. Both are of one pdf, also when a compile replaces it
/// meanwhile.
pub fn read_pdf(
    o: &MainOutputs,
    main_rel: &Utf8UnixPath,
) -> Result<(Vec<u8>, Option<SystemTime>), String> {
    let failed = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::NotFound => no_pdf(main_rel),
        _ => format!("cannot read the compiled pdf of {main_rel}: {e}"),
    };
    let mut file = std::fs::File::open(o.outdir.join(&o.pdf_name)).map_err(failed)?;
    let written = file.metadata().and_then(|m| m.modified()).ok();
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(failed)?;
    Ok((bytes, written))
}

/// Removes a file an earlier compile left, if it is there.
pub fn clear(file: &Path) -> Result<(), String> {
    match std::fs::remove_file(file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!(
            "cannot clear {}: {e}. Close it in other programs, then compile again",
            file.display()
        )),
        _ => Ok(()),
    }
}

/// Where the outputs flock of one main lives: beside its outdir, so
/// cleaning the outputs never removes it.
fn lock_path(out: &MainOutputs) -> PathBuf {
    out.outdir.with_extension(format!("{}.lock", out.main_file))
}

/// The file of an outputs flock, made when it is not there.
fn lock_file(path: &Path) -> Result<std::fs::File, String> {
    path.parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| {
            std::fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(path)
        })
        .map_err(|e| lock_failed(path, &e))
}

fn lock_failed(path: &Path, e: &std::io::Error) -> String {
    format!("outputs lock {}: {e}", path.display())
}

/// Takes the outputs flock of `out`, which serialises writes and reads of
/// one main's outputs across processes; held until the file drops.
/// `on_wait` runs once if another holder makes it wait; a fired `cancel`
/// ends the wait with `Ok(None)`.
pub fn lock(
    out: &MainOutputs,
    cancel: &CancelToken,
    on_wait: &mut dyn FnMut(),
) -> Result<Option<std::fs::File>, String> {
    let path = lock_path(out);
    let file = lock_file(&path)?;
    let mut told = false;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Some(file)),
            Err(std::fs::TryLockError::WouldBlock) => {
                if cancel.is_cancelled() {
                    return Ok(None);
                }
                if !told {
                    on_wait();
                    told = true;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(std::fs::TryLockError::Error(e)) => return Err(lock_failed(&path, &e)),
        }
    }
}

/// Takes the outputs flocks of `out` and of every main file beside it that ever
/// compiled, until they drop. Never waits: refused while a compile or an export
/// has one of them.
pub fn lock_beside(out: &MainOutputs) -> Result<Vec<std::fs::File>, String> {
    let own = lock_path(out);
    // Listed with the others, under the name the disk has for it.
    drop(lock_file(&own)?);
    let dir = own.parent().unwrap_or(&own);
    let failed = |e| format!("cannot list {}: {e}", dir.display());
    let of_dir = out.outdir.file_name().unwrap_or_default();
    let of_dir = format!("{}.", of_dir.to_string_lossy());
    let mut locks = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !(name.starts_with(&of_dir) && name.ends_with(".lock")) {
            continue;
        }
        let file = lock_file(&entry.path())?;
        match file.try_lock() {
            Ok(()) => locks.push(file),
            Err(std::fs::TryLockError::WouldBlock) => {
                return Err(String::from(
                    "a compile or an export is running: clean again when it has ended",
                ));
            }
            Err(std::fs::TryLockError::Error(e)) => return Err(lock_failed(&entry.path(), &e)),
        }
    }
    Ok(locks)
}

/// Remove the build artifacts in the outdir of `o`, those of the other main
/// files in its folder included; sources are never there. Returns how many
/// files went. A missing outdir is already clean. The caller holds the flocks
/// of them all ([`lock_beside`]).
pub fn clean_outputs(o: &MainOutputs) -> Result<usize, String> {
    let entries = match std::fs::read_dir(&o.outdir) {
        Ok(e) => e,
        Err(_) => return Ok(0),
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            // What a run left that was killed with the app.
            // necro-allow rust/swallowed-error: the next run clears one that stays, or fails
            let _ = std::fs::remove_dir_all(entry.path());
        } else if std::fs::remove_file(entry.path()).is_ok() {
            removed += 1;
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_scratch::project;

    const FILES: &[(&str, &str)] = &[("main.tex", "x"), ("ch/a.tex", "y")];

    fn path(rel: &str) -> &Utf8UnixPath {
        Utf8UnixPath::new(rel)
    }

    fn main_tex() -> &'static Utf8UnixPath {
        path("main.tex")
    }

    #[test]
    fn outputs_live_in_the_app_cache_and_round_trip() {
        let (p, root) = &project("outputs-rt", FILES);
        let o = outputs_of(p, main_tex()).unwrap();
        assert_eq!(clean_outputs(&o).unwrap(), 0);
        assert!(engine_log(p, main_tex()).is_err());

        assert!(!o.outdir.starts_with(root));
        std::fs::create_dir_all(o.staged().outdir).unwrap();
        std::fs::write(o.outdir.join("main.pdf"), "%PDF").unwrap();
        std::fs::write(log_path(&o), "a\nb\nc").unwrap();
        assert_eq!(engine_log(p, main_tex()).unwrap(), "a\nb\nc");
        assert_eq!(log_tail(p, main_tex(), 2).unwrap(), "b\nc");

        assert_eq!(clean_outputs(&o).unwrap(), 2);
        assert_eq!(std::fs::read_dir(&o.outdir).unwrap().count(), 0);
        assert!(root.join("main.tex").is_file());
        let _ = std::fs::remove_dir_all(&o.outdir);
    }

    #[test]
    fn outputs_refuse_paths_outside_the_root() {
        let (p, _) = &project("outputs-esc", FILES);
        let mut bads = crate::test_scratch::escapes();
        bads.extend(["ch", "missing.tex", ""]);
        for bad in bads {
            assert!(engine_log(p, path(bad)).is_err(), "{}", bad);
        }
    }

    #[test]
    fn the_pdf_and_its_stamp_appear_with_the_first_compile_and_track_it() {
        let (p, _dir) = &project("outputs-stamp", FILES);
        let o = outputs_of(p, main_tex()).unwrap();
        assert_eq!(output_stamp(&o).unwrap(), None);
        assert_eq!(
            output_pdf_bytes(p, main_tex()).unwrap_err(),
            "main.tex has no compiled pdf: compile it first"
        );
        std::fs::create_dir_all(&o.outdir).unwrap();
        std::fs::write(o.outdir.join(&o.pdf_name), "%PDF-1").unwrap();
        assert_eq!(output_pdf_bytes(p, main_tex()).unwrap(), b"%PDF-1");
        let a = output_stamp(&o).unwrap().unwrap();
        assert_eq!(a.bytes, 6);
        let want = crate::fs::path_url(&o.outdir.join(&o.pdf_name)).unwrap();
        assert_eq!(a.path, want);
        std::fs::write(o.outdir.join(&o.pdf_name), "%PDF-1.7").unwrap();
        assert_ne!(output_stamp(&o).unwrap().unwrap(), a);
        assert!(output_pdf_bytes(p, path("../escape.tex")).is_err());
        let _ = std::fs::remove_dir_all(&o.outdir);
    }

    #[test]
    fn out_dir_shards_tmp_per_root() {
        let a = out_dir_for(Path::new("/tmp"), Path::new("/home/u/paper"));
        let b = out_dir_for(Path::new("/tmp"), Path::new("/home/u/other"));
        assert_ne!(a, b);
        assert!(a.starts_with("/tmp/maleficium-out"));
        assert!(!a.starts_with("/home/u/paper"));
    }

    #[test]
    fn main_outputs_key_by_directory() {
        let cache = Path::new("/c");
        let o = main_outputs(cache, Path::new("/home/u/paper/sub/main.tex")).unwrap();
        assert_eq!(o.dir, PathBuf::from("/home/u/paper/sub"));
        assert_eq!(o.main_file, "main.tex");
        assert_eq!(o.pdf_name, "main.pdf");
        assert_eq!(o.outdir, out_dir_for(cache, &o.dir));
        assert!(main_outputs(cache, Path::new("main.tex")).is_err());
    }

    /// A run that ended well replaces the outputs; of another, TeX's transcript
    /// alone. Nothing of a run stays in its folder, nor reaches the next one.
    #[test]
    fn only_a_whole_run_replaces_the_outputs() {
        let (p, _) = &project("outputs-staged", FILES);
        let o = &outputs_of(p, main_tex()).unwrap();
        let staged = &o.staged();
        let names = ["main.log", "main.mfw", "main.pdf", "main.synctex.gz"];
        let run = |text: &str, whole: bool| {
            unstage(staged).unwrap();
            std::fs::create_dir_all(&staged.outdir).unwrap();
            for name in names {
                std::fs::write(staged.outdir.join(name), text).unwrap();
            }
            place(staged, o, whole)
        };
        let left = || names.map(|n| std::fs::read_to_string(o.outdir.join(n)).unwrap_or_default());
        run("first", true).unwrap();
        assert_eq!(left(), ["first"; 4]);
        run("cut", false).unwrap();
        assert_eq!(left(), ["cut", "first", "first", "first"]);
        run("second", true).unwrap();
        assert_eq!(left(), ["second"; 4]);
        assert!(!staged.outdir.exists());
        // A pdf that cannot be replaced keeps the SyncTeX data that is its own.
        let pdf = o.outdir.join(&o.pdf_name);
        std::fs::remove_file(&pdf).unwrap();
        std::fs::create_dir(&pdf).unwrap();
        let why = run("third", true).unwrap_err();
        assert!(
            why.contains("main.pdf") && why.contains("compile again"),
            "{why}"
        );
        assert_eq!(left(), ["third", "second", "", "second"]);
        // The app was killed: the next run finds none of that.
        assert!(staged.outdir.exists());
        unstage(staged).unwrap();
        assert!(!staged.outdir.exists());
        // The engine did not start: the transcript is not of this run.
        place(staged, o, false).unwrap();
        assert_eq!(left(), ["", "second", "", "second"]);
    }

    #[test]
    fn a_second_lock_waits_for_the_first_or_its_cancel() {
        let (p, _) = &project("outputs-lock", FILES);
        let o = &outputs_of(p, main_tex()).unwrap();
        let mut held = lock(o, &CancelToken::new(), &mut || panic!("nobody holds it")).unwrap();
        let cancel = CancelToken::new();
        let mut waits = 0;
        let stopped = lock(o, &cancel, &mut || {
            waits += 1;
            cancel.cancel();
        });
        assert!(stopped.unwrap().is_none());
        assert_eq!(waits, 1);
        let next = lock(o, &CancelToken::new(), &mut || drop(held.take()));
        assert!(next.unwrap().is_some());
    }
}
