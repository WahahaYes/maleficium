//! Where the app keeps its state and its rebuildable outputs.

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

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

    pub fn data(&self) -> &Path {
        &self.data
    }

    pub fn cache(&self) -> &Path {
        &self.cache
    }

    /// Makes the data folder. Fails, naming it, when no file can be made in it.
    pub fn make_data(&self) -> Result<(), String> {
        let probe = self.data.join(format!("{}.tmp", std::process::id()));
        std::fs::create_dir_all(&self.data)
            .and_then(|()| File::create(&probe))
            .map_err(|e| format!("cannot use the data folder {}: {e}", self.data.display()))?;
        // necro-allow rust/swallowed-error: the folder takes files, and one left behind is empty
        let _ = std::fs::remove_file(probe);
        Ok(())
    }
}

/// Half the SHA-256 of a canonical path: a name for the folder at `canon`.
pub fn path_hash(canon: &Path) -> [u8; 16] {
    let hash = Sha256::digest(canon.as_os_str().as_encoded_bytes());
    std::array::from_fn(|i| hash[i])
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

/// Waits for the advisory lock on the file at `path` ([`lock_file`]). It is held
/// until the file is dropped, against other processes too.
pub(crate) fn lock(path: &Path) -> std::io::Result<File> {
    let file = lock_file(path)?;
    file.lock()?;
    Ok(file)
}

/// The file at `path` that a lock is taken on. It and its folder are made when
/// they are not there.
pub(crate) fn lock_file(path: &Path) -> std::io::Result<File> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
}

/// Writes one of the app's own files, whose lock is held, whole or not at all:
/// a history blob cut short would be taken for the content its name says.
pub(crate) fn write_whole(path: &Path, bytes: &[u8]) -> Result<(), String> {
    write_by(&path.with_extension("tmp"), path, bytes)
}

/// Writes `path` whole or not at all, by the file `tmp` beside it, which no
/// other writer uses meanwhile.
pub(crate) fn write_by(tmp: &Path, path: &Path, bytes: &[u8]) -> Result<(), String> {
    let written = File::create(tmp)
        .and_then(|mut f| f.write_all(bytes).and_then(|()| f.sync_all()))
        .and_then(|()| std::fs::rename(tmp, path));
    written.map_err(|e| {
        // necro-allow rust/swallowed-error: the caller gets the first error, and one left behind is replaced or removed later
        let _ = std::fs::remove_file(tmp);
        e.to_string()
    })
}
