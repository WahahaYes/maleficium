//! The process environment latexml needs, shared by `convert` and `dump`.
//!
//! `prepare` points the process at a scratch folder: a `kpsewhich` link to this
//! executable first on `PATH` (and in `KPSEWHICH`), so latexml's subprocess
//! kpathsea backend resolves every file through `kpsewhich.rs`;
//! `TMPDIR`/`TEMP`/`TMP` at a writable directory (without one
//! `latexml::api::convert_to_html` silently skips post-processing and returns
//! raw LaTeXML XML); and the folders the `kpsewhich` mode reads. The scratch
//! folder is the caller's, who gives each run its own and deletes it.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

/// Tauri's `productName`: the directory the Linux packages install resources
/// under. A unit test keeps it equal to `tauri.conf.json`.
const PRODUCT_NAME: &str = "Maleficium";

#[derive(Default)]
pub struct Options {
    /// The folder of TeX files (`--tex`).
    pub tex: Option<PathBuf>,
    /// Files `kpsewhich` serves before the TeX files (`--binding-dir`).
    pub bindings: Option<PathBuf>,
    /// The caller's folder for this run's own files (`--scratch`), made if it
    /// is not there.
    pub scratch: Option<PathBuf>,
}

/// Where the packaged app keeps its resources, relative to the engine
/// executable (Tauri's `resource_dir`; the engine sits beside the app).
/// Verified on Linux only; the macOS and Windows layouts are read from
/// `tauri-utils` and unverified.
fn resource_dir(exe: &Path) -> Option<PathBuf> {
    let exe_dir = exe.parent()?;
    if cfg!(target_os = "linux") {
        Some(exe_dir.join("..").join("lib").join(PRODUCT_NAME))
    } else if cfg!(target_os = "macos") {
        Some(exe_dir.join("..").join("Resources"))
    } else {
        Some(exe_dir.to_path_buf())
    }
}

/// The directory of latexml format dumps: `--dumps`, else
/// `MALEFICIUM_DUMP_DIR`, else `resources/dumps` in the app's resource
/// directory. A directory without `latex.*.dump.txt` is refused: latexml
/// would run without the LaTeX format, lose expl3, and report packages as
/// missing instead of failing.
pub fn dump_dir(arg: Option<PathBuf>) -> Result<PathBuf, String> {
    let chosen = arg
        .or_else(|| {
            std::env::var_os("MALEFICIUM_DUMP_DIR")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        })
        .or_else(|| {
            let exe = std::env::current_exe().ok()?;
            Some(resource_dir(&exe)?.join("resources").join("dumps"))
        });
    match chosen {
        Some(d) if d.is_dir() && has_latex_dump(&d) => {
            // Absolute: convert changes into the input's directory.
            std::path::absolute(&d).map_err(|e| format!("bad dumps path: {e}"))
        }
        Some(d) if d.is_dir() => Err(format!(
            "no LaTeX format dump (latex.*.dump.txt) in {}; run scripts/build-engine.sh to make it",
            d.display()
        )),
        Some(d) => Err(format!(
            "no format dumps at {}; pass --dumps or set MALEFICIUM_DUMP_DIR",
            d.display()
        )),
        None => Err("no format dumps; pass --dumps or set MALEFICIUM_DUMP_DIR".into()),
    }
}

fn has_latex_dump(dir: &Path) -> bool {
    fs::read_dir(dir).is_ok_and(|entries| {
        entries.flatten().any(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            name.starts_with("latex.") && name.ends_with(".dump.txt")
        })
    })
}

/// Sets the environment up and returns the scratch folder's absolute path.
pub fn prepare(o: &Options) -> Result<PathBuf, String> {
    let tex = folder(o.tex.as_deref().ok_or("no --tex folder")?)?;
    // SAFETY: prepare runs before any worker thread spawns, so nothing else touches the environment concurrently.
    unsafe {
        std::env::set_var("MALEFICIUM_TEX", tex);
    }
    if let Some(d) = &o.bindings {
        let d = folder(d)?;
        // SAFETY: prepare runs before any worker thread spawns, so nothing else touches the environment concurrently.
        unsafe {
            std::env::set_var("MALEFICIUM_BINDINGS", d);
        }
    }
    let scratch = std::path::absolute(o.scratch.as_deref().ok_or("no --scratch folder")?)
        .map_err(|e| format!("bad --scratch: {e}"))?;
    let (bin, tmp) = (scratch.join("bin"), scratch.join("tmp"));
    for d in [&bin, &tmp] {
        fs::create_dir_all(d).map_err(|e| format!("cannot create {}: {e}", d.display()))?;
    }

    let exe = std::env::current_exe().map_err(|e| format!("cannot find the engine: {e}"))?;
    let link = bin.join(if cfg!(windows) {
        "kpsewhich.exe"
    } else {
        "kpsewhich"
    });
    link_executable(&exe, &link)?;

    let mut path: Vec<PathBuf> = vec![bin];
    path.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));
    let path: OsString = std::env::join_paths(path).map_err(|e| format!("bad PATH: {e}"))?;
    // SAFETY: prepare runs before any worker thread spawns, so nothing else touches the environment concurrently.
    unsafe {
        std::env::set_var("PATH", path);
    }
    // SAFETY: prepare runs before any worker thread spawns, so nothing else touches the environment concurrently.
    unsafe {
        std::env::set_var("KPSEWHICH", &link);
    }
    for var in ["TMPDIR", "TEMP", "TMP"] {
        // SAFETY: prepare runs before any worker thread spawns, so nothing else touches the environment concurrently.
        unsafe {
            std::env::set_var(var, &tmp);
        }
    }
    Ok(scratch)
}

/// The absolute path of a folder that must be there.
fn folder(dir: &Path) -> Result<PathBuf, String> {
    if !dir.is_dir() {
        return Err(format!("no folder at {}", dir.display()));
    }
    std::path::absolute(dir).map_err(|e| format!("bad path {}: {e}", dir.display()))
}

/// A symlink to the engine on unix; a copy on Windows, where creating a
/// symlink needs a privilege.
fn link_executable(exe: &Path, link: &Path) -> Result<(), String> {
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(exe, link);
    #[cfg(not(unix))]
    let made = fs::copy(exe, link).map(|_| ());
    made.map_err(|e| format!("cannot link {} to {}: {e}", link.display(), exe.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn product_name_matches_the_tauri_config() {
        let conf = include_str!("../../tauri.conf.json");
        assert!(
            conf.contains(&format!("\"productName\": \"{PRODUCT_NAME}\"")),
            "PRODUCT_NAME drifted from tauri.conf.json"
        );
    }

    #[test]
    fn dump_dir_prefers_the_argument_and_reports_a_missing_directory() {
        let here = std::env::temp_dir().join(format!("maleficium-dumps-{}", std::process::id()));
        fs::create_dir_all(&here).unwrap();
        fs::write(here.join("latex.2022.dump.txt"), "").unwrap();
        assert_eq!(dump_dir(Some(here.clone())).unwrap(), here);
        let missing = here.join("maleficium-no-such-dumps");
        let err = dump_dir(Some(missing.clone())).unwrap_err();
        assert!(err.contains(&missing.display().to_string()), "{err}");
        let _ = fs::remove_dir_all(&here);
    }

    #[test]
    fn dump_dir_refuses_a_directory_without_the_latex_dump() {
        let here =
            std::env::temp_dir().join(format!("maleficium-no-latex-dump-{}", std::process::id()));
        fs::create_dir_all(&here).unwrap();
        fs::write(here.join("plain.2022.dump.txt"), "").unwrap();
        let err = dump_dir(Some(here.clone())).unwrap_err();
        assert!(err.contains("scripts/build-engine.sh"), "{err}");
        assert!(err.contains(&here.display().to_string()), "{err}");
        let _ = fs::remove_dir_all(&here);
    }
}
