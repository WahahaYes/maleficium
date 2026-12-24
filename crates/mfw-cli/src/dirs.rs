//! The session dirs: the OS app dirs, or the ones the caller or the
//! environment names.

use std::path::{Path, PathBuf};

use mfw_project::Dirs;
use mfw_project::dirs::env_path;

const APP_ID: &str = "io.github.wahahayes.maleficium";

/// `<base>/<app id>`, else the OS tmp tree when the OS reports no base.
/// `dirs` is what Tauri's `appDataDir()`/`appCacheDir()` resolve through,
/// so the service and the webview agree on every OS: XDG dirs (else
/// `~/.local/share`, `~/.cache`) on Linux, `~/Library/...` on macOS,
/// `%APPDATA%` and `%LOCALAPPDATA%` on Windows.
fn app_dir(base: Option<PathBuf>) -> PathBuf {
    base.unwrap_or_else(std::env::temp_dir).join(APP_ID)
}

/// The OS app dirs, the ones Tauri's `appDataDir()`/`appCacheDir()` name.
/// The window runs on these and ignores `MFW_DATA_DIR` and `MFW_CACHE_DIR`.
pub fn app() -> Dirs {
    Dirs::new(&app_dir(::dirs::data_dir()), &app_dir(::dirs::cache_dir()))
}

/// `data_dir` (`--data-dir`), else `MFW_DATA_DIR`, as [`Dirs::under`]; else
/// [`app`]. `MFW_CACHE_DIR` then replaces the cache alone.
pub(crate) fn resolve(data_dir: Option<&Path>) -> Dirs {
    let dirs = match data_dir
        .map(Path::to_path_buf)
        .or_else(|| env_path("MFW_DATA_DIR"))
    {
        Some(d) => Dirs::under(&d),
        None => app(),
    };
    match env_path("MFW_CACHE_DIR") {
        Some(cache) => Dirs::new(dirs.data(), &cache),
        None => dirs,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_dirs_resolve_the_app_id() {
        let d = app();
        assert!(d.data().ends_with(APP_ID));
        assert!(d.cache().ends_with(APP_ID));
    }
}
