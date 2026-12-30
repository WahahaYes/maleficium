//! The session dirs: the OS app dirs, or the ones the caller or the
//! environment names.

use std::path::{Path, PathBuf};

use mfw_project::Dirs;
use mfw_project::dirs::{env_path, path_hash};
use mfw_project::guard::resolved;

const APP_ID: &str = "io.github.wahahayes.maleficium";

/// `<base>/<folder>`, else the OS tmp tree when the OS reports no base. The
/// bases are the XDG dirs (else `~/.local/share`, `~/.cache`) on Linux,
/// `~/Library/...` on macOS, `%APPDATA%` and `%LOCALAPPDATA%` on Windows.
fn app_dir(base: Option<PathBuf>, folder: &Path) -> PathBuf {
    base.unwrap_or_else(std::env::temp_dir).join(folder)
}

/// The app's folder in a base: the app id, and in a debug build one folder of
/// `<app id>.dev` for each checkout, named for its root.
fn app_folder(debug_root: Option<&Path>) -> PathBuf {
    let Some(root) = debug_root else {
        return APP_ID.into();
    };
    let hash = u128::from_be_bytes(path_hash(&resolved(root)));
    Path::new(&format!("{APP_ID}.dev")).join(format!("{:016x}", hash >> 64))
}

/// `data_dir` (`--data-dir`), else `MFW_DATA_DIR`, as [`Dirs::under`]; else
/// the app's folders. `cache_dir` (`--cache-dir`), else `MFW_CACHE_DIR`, then
/// replaces the cache alone.
pub(crate) fn resolve(data_dir: Option<&Path>, cache_dir: Option<&Path>) -> Dirs {
    let checkout = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    let debug_root = cfg!(debug_assertions).then_some(checkout);
    resolve_from(data_dir, cache_dir, env_path, debug_root)
}

/// [`resolve`] with the environment and a debug build's checkout given.
fn resolve_from(
    data_dir: Option<&Path>,
    cache_dir: Option<&Path>,
    env: impl Fn(&str) -> Option<PathBuf>,
    debug_root: Option<&Path>,
) -> Dirs {
    let named = |option: Option<&Path>, name| option.map(Path::to_path_buf).or_else(|| env(name));
    let dirs = match named(data_dir, "MFW_DATA_DIR") {
        Some(d) => Dirs::under(&d),
        None => {
            let folder = app_folder(debug_root);
            let data = app_dir(::dirs::data_dir(), &folder);
            Dirs::new(&data, &app_dir(::dirs::cache_dir(), &folder))
        }
    };
    match named(cache_dir, "MFW_CACHE_DIR") {
        Some(cache) => Dirs::new(dirs.data(), &cache),
        None => dirs,
    }
}
