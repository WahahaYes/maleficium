//! The TeX files every engine run reads: one flat folder, pinned in
//! `pins.toml` and shared by every Maleficium on the computer. A folder that
//! is there is complete.

use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use serde::Serialize;
use ts_rs::TS;

use crate::dirs::env_path;
use crate::engine::EngineCfg;
use crate::proc::{self, CancelToken, ChildSpec, Ended, Stream};

const URL: &str = env!("MFW_TEX_URL");
const SHA256: &str = env!("MFW_TEX_SHA256");

/// The install a run does first, sizes in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TexInstall {
    pub download_bytes: u64,
    pub installed_bytes: u64,
}

const INSTALL: TexInstall = TexInstall {
    download_bytes: bytes(env!("MFW_TEX_DOWNLOAD")),
    installed_bytes: bytes(env!("MFW_TEX_INSTALLED")),
};

/// A pinned size. build.rs passes digits alone.
const fn bytes(digits: &str) -> u64 {
    let digits = digits.as_bytes();
    let (mut n, mut i) = (0, 0);
    while i < digits.len() {
        n = n * 10 + (digits[i] - b'0') as u64;
        i += 1;
    }
    n
}

/// What an install is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum TexStep {
    /// Another process installs the same folder.
    Waiting,
    Download,
    Check,
    Unpack,
}

/// Where an install is: its step, with the bytes done and in total.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
pub struct TexFiles {
    pub step: TexStep,
    pub done: u64,
    pub total: u64,
}

/// What [`ensure`] tells about an install.
pub enum Install<'a> {
    At(TexFiles),
    Ended(&'a Result<(), String>),
}

/// `MFW_TEX`, else the pinned folder in `local_data`, the user's folder for
/// data that stays on this computer.
pub fn dir(local_data: Option<PathBuf>) -> PathBuf {
    env_path("MFW_TEX").unwrap_or_else(|| {
        local_data
            .unwrap_or_else(std::env::temp_dir)
            .join("maleficium-tex")
            .join(&SHA256[..16])
    })
}

/// The install the next run in `dir` does first, if the folder is not there.
pub fn to_install(dir: &Path) -> Option<TexInstall> {
    (!dir.is_dir()).then_some(INSTALL)
}

/// Whether the folder is there without a file `name`. It is flat, so it lacks
/// every name that is a path.
pub(crate) fn lacks(dir: &Path, name: &str) -> bool {
    let mut parts = Path::new(name).components();
    let flat = matches!(
        (parts.next(), parts.next()),
        (Some(Component::Normal(only)), None) if only == name
    );
    dir.is_dir() && !(flat && dir.join(name).is_file())
}

/// Makes sure the engine's TeX folder is there, installing it when it is not.
/// It has no time limit; `cancel` stops it, and the next install goes on from
/// what it left. An error is a sentence for the user.
pub fn ensure(
    engine: &EngineCfg,
    cancel: &CancelToken,
    on: &mut dyn FnMut(Install<'_>),
) -> Result<(), String> {
    if engine.tex.is_dir() {
        return Ok(());
    }
    let ended = install(engine, cancel, on);
    on(Install::Ended(&ended));
    ended
}

fn install(
    engine: &EngineCfg,
    cancel: &CancelToken,
    on: &mut dyn FnMut(Install<'_>),
) -> Result<(), String> {
    let beside = engine.tex.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(beside)
        .map_err(|e| format!("cannot make the folder {}: {e}", beside.display()))?;
    let mut child = ChildSpec::new(engine.require_exe()?, beside);
    child.args = vec![
        "tex".into(),
        "--url".into(),
        URL.into(),
        "--sha256".into(),
        SHA256.into(),
        "--dir".into(),
        (&engine.tex).into(),
    ];
    child.precheck = engine.precheck.clone();
    let mut reason = None;
    let ended = proc::run(
        &child,
        Duration::MAX,
        cancel,
        &mut |stream, line| match stream {
            Stream::Stdout => {
                if let Some(at) = progress(line) {
                    on(Install::At(at));
                }
            }
            Stream::Stderr => {
                if let Some(why) = proc::error_line(line) {
                    reason = Some(why);
                }
            }
        },
    );
    match ended {
        Ended::Exited(s) if s.success() => Ok(()),
        Ended::Exited(s) => {
            Err(reason.unwrap_or_else(|| format!("the TeX files were not installed ({s})")))
        }
        Ended::Cancelled | Ended::TimedOut => {
            Err(String::from("the install of the TeX files was cancelled"))
        }
        Ended::SpawnFailed(e) => Err(e),
        Ended::Updated(_) => Err(String::from(proc::UPDATED)),
    }
}

/// The engine's `progress <step> <done> <total>` line.
fn progress(line: &str) -> Option<TexFiles> {
    let mut words = line.strip_prefix("progress ")?.split(' ');
    let step = match words.next()? {
        "waiting" => TexStep::Waiting,
        "download" => TexStep::Download,
        "check" => TexStep::Check,
        "unpack" => TexStep::Unpack,
        _ => return None,
    };
    Some(TexFiles {
        step,
        done: words.next()?.parse().ok()?,
        total: words.next()?.parse().ok()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_is_named_by_the_pin_and_lacks_what_is_not_a_file_in_it() {
        let data = crate::test_scratch::dir("tex-folder");
        let _ = std::fs::remove_dir_all(&data);
        let tex = data.join("maleficium-tex").join(&SHA256[..16]);
        if env_path("MFW_TEX").is_none() {
            assert_eq!(dir(Some(data.clone())), tex);
        }
        // Nothing is said to be lacking before the install.
        assert!(to_install(&tex).is_some_and(|i| i.installed_bytes > i.download_bytes));
        assert!(!lacks(&tex, "nope.sty"));

        std::fs::create_dir_all(&tex).unwrap();
        std::fs::write(tex.join("a.sty"), "").unwrap();
        std::fs::write(tex.with_file_name("b.sty"), "").unwrap();
        assert_eq!(to_install(&tex), None);
        assert!(!lacks(&tex, "a.sty"));
        for name in ["b.sty", "../b.sty", "./a.sty", "a.sty/", "..", ""] {
            assert!(lacks(&tex, name), "{name}");
        }
        let absolute = tex.join("a.sty");
        assert!(lacks(&tex, &absolute.to_string_lossy()));
    }

    #[test]
    fn a_progress_line_is_a_known_step_and_two_counts() {
        let at = progress("progress download 5 10").unwrap();
        assert_eq!((at.step, at.done, at.total), (TexStep::Download, 5, 10));
        for line in ["progress", "progress mystery 1 2", "progress check 1", "x"] {
            assert_eq!(progress(line), None, "{line}");
        }
    }
}
