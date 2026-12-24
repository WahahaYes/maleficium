//! Scratch dirs for tests: one root per test process under the OS temp dir,
//! removed when the process exits. Roots left by processes that died without
//! exiting cleanly are swept on first use.

use std::path::PathBuf;
use std::sync::Once;

const PREFIX: &str = "maleficium-cargo-test-";

static INIT: Once = Once::new();

fn root_of(pid: u32) -> PathBuf {
    std::env::temp_dir().join(format!("{PREFIX}{pid}"))
}

extern "C" fn remove_root() {
    let _ = std::fs::remove_dir_all(root_of(std::process::id()));
}

/// Remove roots whose process is gone.
fn sweep() {
    let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name();
        let Some(pid) = name
            .to_str()
            .and_then(|n| n.strip_prefix(PREFIX))
            .and_then(|p| p.parse::<u32>().ok())
        else {
            continue;
        };
        if pid != std::process::id() && !alive(pid) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

#[cfg(target_os = "linux")]
fn alive(pid: u32) -> bool {
    std::path::Path::new(&format!("/proc/{pid}")).exists()
}

#[cfg(all(unix, not(target_os = "linux")))]
fn alive(pid: u32) -> bool {
    // SAFETY: signal 0 only checks that the process exists.
    unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
}

/// No liveness probe without a Windows API dependency, so never sweep there:
/// a stale root in the temp dir is harmless, deleting a live one is not.
#[cfg(windows)]
fn alive(_pid: u32) -> bool {
    true
}

/// Paths every project-scoped call must refuse, spelled the ways this OS
/// accepts: parent escapes and absolute paths to real files outside any
/// project, plus on Windows the backslash, drive, rooted, verbatim and
/// drive-relative forms. (UNC shares are left out: resolving one can wait
/// on the network.)
pub fn escapes() -> Vec<&'static str> {
    let mut v = vec!["../outside.tex", "/etc/hostname"];
    if cfg!(windows) {
        v.extend([
            r"..\outside.tex",
            r"a\..\..\outside.tex",
            r"C:\Windows\win.ini",
            r"\Windows\win.ini",
            r"\\?\C:\Windows\win.ini",
            r"C:outside.tex",
        ]);
    }
    v
}

/// A path for `name` inside this process's scratch root. The dir itself is
/// not created; callers set it up as they need.
pub fn dir(name: &str) -> PathBuf {
    INIT.call_once(|| {
        sweep();
        let _ = std::fs::create_dir_all(root_of(std::process::id()));
        // SAFETY: registers a plain extern "C" fn with no captured state.
        unsafe {
            libc::atexit(remove_root);
        }
    });
    root_of(std::process::id()).join(name)
}

/// Copies the tree at `from` to `to`, creating `to`.
pub fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let t = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), &t).unwrap();
        }
    }
}

/// A project in a new folder `name` holding `files`, and that folder.
#[cfg(test)]
pub(crate) fn project(
    name: &'static str,
    files: &[(&str, &str)],
) -> (crate::Project<'static>, PathBuf) {
    static DIRS: std::sync::LazyLock<crate::Dirs> = std::sync::LazyLock::new(crate::Dirs::scratch);
    let dir = dir(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (rel, text) in files {
        let file = dir.join(rel);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    let root = dunce::canonicalize(&dir).unwrap();
    let project = crate::Project {
        id: name,
        root: root.clone(),
        dirs: &DIRS,
    };
    (project, root)
}
