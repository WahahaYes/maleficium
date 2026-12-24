//! Where the app keeps its state and its rebuildable outputs.

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::guard;

/// Where a session keeps its state (`data`) and its rebuildable outputs
/// (`cache`). Both are absolute and resolved through their existing
/// ancestors, so a path built on one compares equal to the canonical path
/// of the same place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dirs {
    data: PathBuf,
    cache: PathBuf,
}

impl Dirs {
    pub fn new(data: &Path, cache: &Path) -> Self {
        Self {
            data: guard::resolved(&absolute_path(data)),
            cache: guard::resolved(&absolute_path(cache)),
        }
    }

    /// `--data-dir D`: the data in `D`, the cache in `D/cache`.
    pub fn under(dir: &Path) -> Self {
        Self::new(dir, &dir.join("cache"))
    }

    /// This test process's own dirs, removed when it exits.
    #[cfg(any(test, feature = "test-support"))]
    pub fn scratch() -> Self {
        let dir = crate::test_scratch::dir("dirs");
        Self::new(&dir.join("data"), &dir.join("cache"))
    }

    pub fn data(&self) -> &Path {
        &self.data
    }

    pub fn cache(&self) -> &Path {
        &self.cache
    }
}

/// A non-empty path from the environment, made absolute.
pub fn env_path(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .filter(|v| !v.is_empty())
        .map(absolute_path)
}

/// `path` against the current directory: engine spawns change directory
/// first, so a relative path given by a user would no longer resolve. The
/// path stays as given when the current directory is unreadable.
pub fn absolute_path(path: impl Into<PathBuf>) -> PathBuf {
    let path = path.into();
    std::path::absolute(&path).unwrap_or(path)
}

/// Waits for the advisory lock on the file at `path`, making it and its folder
/// first. It is held until the file is dropped, against other processes too.
pub(crate) fn lock(path: &Path) -> std::io::Result<File> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    file.lock()?;
    Ok(file)
}

/// Writes one of the app's own files, whose lock is held, whole or not at all:
/// a history blob cut short would be taken for the content its name says.
pub(crate) fn write_whole(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    let written = File::create(&tmp)
        .and_then(|mut f| f.write_all(bytes).and_then(|()| f.sync_all()))
        .and_then(|()| std::fs::rename(&tmp, path));
    written.map_err(|e| {
        // necro-allow rust/swallowed-error: the caller gets the first error; the next write of this file replaces what is left
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

/// djb2 hex (8 chars) for per-project dir sharding.
pub(crate) fn hash_root(root: &str) -> String {
    let mut h: u32 = 5381;
    for b in root.bytes() {
        h = h.wrapping_mul(33).wrapping_add(b as u32);
    }
    format!("{:08x}", h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_root_is_deterministic_8_hex() {
        assert_eq!(hash_root("/home/u/paper"), hash_root("/home/u/paper"));
        assert_ne!(hash_root("/home/u/other"), hash_root("/home/u/paper"));
        let h = hash_root("/home/u/paper");
        assert_eq!(h.len(), 8);
        assert!(h.chars().all(|c| c.is_ascii_hexdigit()));
        // The frontend keys main-file associations and trash by this id and
        // never rehashes (UTF-8 bytes: a UTF-16 hash gave 6ea6b60c here).
        assert_eq!(hash_root("/home/josé/thèse"), "53bf67b2");
    }

    #[test]
    fn a_data_dir_holds_the_cache() {
        let dirs = Dirs::under(&crate::test_scratch::dir("under"));
        assert_eq!(dirs.cache(), dirs.data().join("cache"));
    }

    #[test]
    fn a_relative_path_is_made_absolute_against_the_current_dir() {
        let cwd = std::env::current_dir().unwrap();
        assert_eq!(
            absolute_path("bin/maleficium-engine"),
            cwd.join("bin/maleficium-engine")
        );
    }
}
