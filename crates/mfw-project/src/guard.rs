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

/// Whether `path` is `dir` or in it, both as [`resolved`] gives them. A name
/// that is not on disk yet has no letter case of its own: on many disks another
/// spelling of it makes the same file.
pub(crate) fn holds(dir: &Path, path: &Path) -> bool {
    let fold = |name: Component| name.as_os_str().to_string_lossy().to_lowercase();
    let (mut at, mut names) = (PathBuf::new(), path.components());
    dir.components().all(|want| {
        let free = |name| !crate::fs::occupied(&at.join(name));
        let same = names.next().is_some_and(|name| {
            name == want || fold(name) == fold(want) && free(name) && free(want)
        });
        at.push(want);
        same
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Fresh canonical scratch dir per test (pid + name; cleaned first).
    fn scratch(name: &str) -> PathBuf {
        let base = crate::test_scratch::dir(&format!("guard-{}", name));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        dunce::canonicalize(&base).unwrap()
    }

    #[test]
    fn rejects_empty_and_nul() {
        assert!(reject_empty_nul("").is_err());
        assert!(reject_empty_nul("a\0b").is_err());
        assert!(reject_empty_nul("/ok/path").is_ok());
        assert!(canonical_root("").is_err());
        assert!(canonical_root("/tmp/a\0b").is_err());
    }

    #[test]
    fn requires_absolute_root() {
        assert!(canonical_root("relative/path").is_err());
        assert!(canonical_root("../up").is_err());
    }

    #[test]
    fn fails_closed_on_missing_path() {
        let missing = crate::test_scratch::dir("guard-missing");
        let _ = fs::remove_dir_all(&missing);
        assert!(canonical_root(&missing.to_string_lossy()).is_err());
    }

    #[test]
    fn within_goes_by_the_folder_not_its_path() {
        let base = scratch("within");
        let dir = base.join("Paper");
        fs::create_dir_all(dir.join("ch")).unwrap();
        fs::create_dir_all(base.join("Paper 2")).unwrap();
        fs::write(dir.join("a.tex"), "x").unwrap();
        // A second name of the file, as a second path of a folder would be.
        fs::hard_link(dir.join("a.tex"), base.join("b.tex")).unwrap();
        let mut cases = vec![
            ("Paper", "Paper", true),
            ("Paper/ch/new/x.pdf", "Paper", true),
            ("Paper/ch/../x.pdf", "Paper", true),
            ("Paper/a.tex", "b.tex", true),
            ("Paper 2/x.pdf", "Paper", false),
            ("Paper/../x.pdf", "Paper", false),
            ("Paper", "Paper/ch", false),
            ("Paper", "missing", false),
            ("missing/x.pdf", "missing", true),
        ];
        if cfg!(any(windows, target_os = "macos")) {
            cases.extend([("PAPER/x.pdf", "Paper", true), ("Paper/ch", "PAPER", true)]);
        }
        for (path, dir, want) in cases {
            let got = within(&base.join(path), &base.join(dir));
            assert_eq!(got, Ok(want), "{path} in {dir}");
        }
    }

    #[test]
    fn a_missing_name_is_held_in_any_letter_case() {
        let base = scratch("holds");
        fs::create_dir_all(base.join("ch")).unwrap();
        fs::write(base.join("ch/a.tex"), "x").unwrap();
        let ignores_case = cfg!(any(windows, target_os = "macos"));
        for (dir, path, want) in [
            ("ch", "ch/a.tex", true),
            ("ch/a.tex", "ch/a.tex", true),
            ("ch/a.tex", "ch", false),
            ("c", "ch/a.tex", false),
            ("ch/new.tex", "ch/New.tex", true),
            ("new", "New/deep/a.tex", true),
            ("ch/A.tex", "ch/a.tex", ignores_case),
            ("ch/a.tex", "ch/A.tex", ignores_case),
            ("CH/new.tex", "ch/new.tex", ignores_case),
        ] {
            let [at, path_at] = [dir, path].map(|p| resolved(&base.join(p)));
            assert_eq!(holds(&at, &path_at), want, "{path} in {dir}");
        }
    }

    #[test]
    #[cfg(windows)]
    fn a_share_is_spelled_as_people_write_it() {
        for (canonical, want) in [
            (r"\\?\UNC\srv\papers", r"\\srv\papers"),
            (r"\\?\UNC\srv\c$\a b\main.tex", r"\\srv\c$\a b\main.tex"),
            (r"\\?\UNC\srv\papers\aux", r"\\?\UNC\srv\papers\aux"),
            (r"\\?\UNC\srv\papers\end.", r"\\?\UNC\srv\papers\end."),
            (r"C:\papers", r"C:\papers"),
        ] {
            assert_eq!(plain_share(canonical.into()), Path::new(want));
        }
        let main = crate::fs::rel_to(
            &plain_share(r"\\?\UNC\srv\papers".into()),
            &plain_share(r"\\?\UNC\srv\papers\main.tex".into()),
        );
        assert_eq!(main.unwrap(), "main.tex");
    }

    #[test]
    fn requires_directory_for_roots() {
        let base = scratch("isdir");
        let file = base.join("f.tex");
        fs::write(&file, "x").unwrap();
        assert!(canonical_root(&file.to_string_lossy()).is_err());
        assert_eq!(
            canonical_root(&base.to_string_lossy()).unwrap(),
            dunce::canonicalize(&base).unwrap()
        );
    }
}
