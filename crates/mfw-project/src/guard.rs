//! Input validation shared by every adapter. Callers never trust their
//! input; there is no client-side mirror of these checks.

use same_file::Handle;
use std::path::{Component, Path, PathBuf};

/// Reject empty strings and anything containing a NUL byte. Every check
/// below starts here — NUL would truncate at C boundaries downstream.
pub(crate) fn reject_empty_nul(raw: &str) -> Result<&str, String> {
    if raw.is_empty() {
        return Err("forbidden path: empty".to_string());
    }
    if raw.contains('\0') {
        return Err("forbidden path: NUL byte".to_string());
    }
    Ok(raw)
}

/// Require an absolute path (pure — no fs access). Relative strings
/// would resolve against an attacker-influenced CWD, so they never validate.
fn require_absolute(path: &Path, raw: &str) -> Result<(), String> {
    if !path.is_absolute() {
        return Err(format!("forbidden path (not absolute): {}", raw));
    }
    Ok(())
}

/// The canonical path of `path`, spelled as people and the engine read it:
/// `C:\...` or `\\server\share\...`, and `\\?\...` only when a name in it has no
/// other spelling.
pub(crate) fn canonicalize(path: &Path) -> std::io::Result<PathBuf> {
    dunce::canonicalize(path).map(plain_share)
}

/// `path` without the `\\?\UNC\` of a network share, which `dunce` keeps.
fn plain_share(path: PathBuf) -> PathBuf {
    let plain = |name: &str| {
        let on_a_disk = PathBuf::from(format!(r"\\?\C:\{name}"));
        dunce::simplified(&on_a_disk) != on_a_disk
    };
    match path.to_str().and_then(|p| p.strip_prefix(r"\\?\UNC\")) {
        Some(share) if share.split('\\').all(plain) => PathBuf::from(format!(r"\\{share}")),
        _ => path,
    }
}

/// Validate a candidate project root: non-empty, no NUL, absolute,
/// canonicalizable (fails closed on missing paths — symlinks resolved), and
/// a directory. Returns the canonical path.
pub fn canonical_root(raw: &str) -> Result<PathBuf, String> {
    reject_empty_nul(raw)?;
    let path = Path::new(raw);
    require_absolute(path, raw)?;
    let canon =
        canonicalize(path).map_err(|e| format!("forbidden path (unresolvable): {}: {}", raw, e))?;
    if !canon.is_dir() {
        return Err(format!("forbidden path (not a directory): {}", raw));
    }
    Ok(canon)
}

/// `p` with its longest existing prefix canonicalized and the rest joined
/// on lexically (`..` pops, `.` drops): where it would land.
pub fn resolved(p: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut cur = p;
    loop {
        if let Ok(c) = canonicalize(cur) {
            return rest.iter().rev().fold(c, |mut acc, part| {
                match part {
                    Component::ParentDir => {
                        acc.pop();
                    }
                    Component::CurDir => {}
                    _ => acc.push(part),
                }
                acc
            });
        }
        match (cur.parent(), cur.components().next_back()) {
            (Some(parent), Some(last)) => {
                rest.push(last);
                cur = parent;
            }
            _ => return p.to_path_buf(),
        }
    }
}

/// Whether `path`, which need not exist, is `dir` or in it: by their canonical
/// paths, or by what the folders are on disk, as one folder may have several
/// paths (another letter case, a network share of this computer).
pub fn within(path: &Path, dir: &Path) -> Result<bool, String> {
    let path = resolved(path);
    if path.starts_with(resolved(dir)) {
        return Ok(true);
    }
    let dir = match Handle::from_path(dir) {
        Ok(dir) => dir,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(format!("cannot open {}: {e}", dir.display())),
    };
    // What cannot be opened is not `dir`, which was.
    Ok(path
        .ancestors()
        .any(|at| Handle::from_path(at).is_ok_and(|at| at == dir)))
}
