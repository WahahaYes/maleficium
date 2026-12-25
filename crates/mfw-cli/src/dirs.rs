//! The session dirs: the OS app dirs, or the ones the caller or the
//! environment names.

use std::path::{Path, PathBuf};

use mfw_project::Dirs;
use mfw_project::dirs::env_path;

const APP_ID: &str = "io.github.wahahayes.maleficium";

/// `<base>/<folder>`, else the OS tmp tree when the OS reports no base. The
/// bases are the XDG dirs (else `~/.local/share`, `~/.cache`) on Linux,
/// `~/Library/...` on macOS, `%APPDATA%` and `%LOCALAPPDATA%` on Windows.
fn app_dir(base: Option<PathBuf>, folder: &Path) -> PathBuf {
    base.unwrap_or_else(std::env::temp_dir).join(folder)
}

/// `data_dir` (`--data-dir`), else `MFW_DATA_DIR`, as [`Dirs::under`]; else
/// the app's folders. `MFW_CACHE_DIR` then replaces the cache alone.
pub(crate) fn resolve(data_dir: Option<&Path>) -> Dirs {
    resolve_from(data_dir, env_path)
}

/// [`resolve`] with the environment given.
fn resolve_from(data_dir: Option<&Path>, env: impl Fn(&str) -> Option<PathBuf>) -> Dirs {
    let named = data_dir.map(Path::to_path_buf);
    let dirs = match named.or_else(|| env("MFW_DATA_DIR")) {
        Some(d) => Dirs::under(&d),
        None => {
            let folder = Path::new(APP_ID);
            let data = app_dir(::dirs::data_dir(), folder);
            Dirs::new(&data, &app_dir(::dirs::cache_dir(), folder))
        }
    };
    match env("MFW_CACHE_DIR") {
        Some(cache) => Dirs::new(dirs.data(), &cache),
        None => dirs,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argv_beats_the_environment_which_beats_the_app_folders() {
        let base = mfw_project::test_scratch::dir("resolve");
        let at = |name: &str| base.join(name);
        let app = |folder: &Path| {
            Dirs::new(
                &app_dir(::dirs::data_dir(), folder),
                &app_dir(::dirs::cache_dir(), folder),
            )
        };
        let release = app(Path::new(APP_ID));
        for (argv, data, cache, expected) in [
            (None, None, None, release.clone()),
            (None, Some("env"), None, Dirs::under(&at("env"))),
            (Some("argv"), Some("env"), None, Dirs::under(&at("argv"))),
            (
                Some("argv"),
                None,
                Some("cache"),
                Dirs::new(&at("argv"), &at("cache")),
            ),
            (
                None,
                None,
                Some("cache"),
                Dirs::new(release.data(), &at("cache")),
            ),
        ] {
            let env = |key: &str| match key {
                "MFW_DATA_DIR" => data.map(at),
                "MFW_CACHE_DIR" => cache.map(at),
                _ => None,
            };
            let argv = argv.map(at);
            let dirs = resolve_from(argv.as_deref(), env);
            assert_eq!(dirs, expected, "{argv:?} {data:?} {cache:?}");
        }
    }
}
