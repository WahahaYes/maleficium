//! The TeX files every engine run reads: one flat folder, pinned in
//! `pins.toml` and shared by every Maleficium on the computer. A folder that
//! is there is complete.

use std::collections::BTreeSet;
use std::fs::{File, TryLockError};
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use serde::Serialize;
use ts_rs::TS;

use crate::dirs::lock_file;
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

/// The pinned folder in `local_data`, the user's folder for data that stays on
/// this computer.
pub fn pinned(local_data: Option<PathBuf>) -> PathBuf {
    local_data
        .unwrap_or_else(std::env::temp_dir)
        .join("maleficium-tex")
        .join(&SHA256[..ID_LEN])
}

/// How many digits of a zip's checksum name its folder.
const ID_LEN: usize = 16;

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
/// what it left. An error is a sentence for the user. No Maleficium removes the
/// pinned folder while the caller holds the result, a shared lock beside it. A
/// folder the user named is never removed, and may take no lock.
pub fn ensure(
    engine: &EngineCfg,
    cancel: &CancelToken,
    on: &mut dyn FnMut(Install<'_>),
) -> Result<Option<File>, String> {
    let path = beside(&engine.tex, ".lock");
    let failed = |e| format!("cannot lock {}: {e}", path.display());
    loop {
        if !engine.tex.is_dir() {
            let ended = install(engine, cancel, on);
            on(Install::Ended(&ended));
            ended?;
        }
        if !engine.tex_pinned {
            return Ok(None);
        }
        let lock = lock_file(&path).map_err(failed)?;
        match lock.try_lock_shared() {
            // It may have been removed before the lock was taken.
            Ok(()) if engine.tex.is_dir() => return Ok(Some(lock)),
            Ok(()) => {}
            Err(TryLockError::WouldBlock) if cancel.is_cancelled() => {
                return Err(String::from(CANCELLED));
            }
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(50)),
            Err(TryLockError::Error(e)) => return Err(failed(e)),
        }
    }
}

const CANCELLED: &str = "the install of the TeX files was cancelled";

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
        Ended::Exited(s) if s.success() && engine.tex.is_dir() => Ok(()),
        Ended::Exited(s) => {
            Err(reason.unwrap_or_else(|| format!("the TeX files were not installed ({s})")))
        }
        Ended::Cancelled | Ended::TimedOut => Err(String::from(CANCELLED)),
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

/// The TeX files that [`remove`] deletes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct TexRemoval {
    /// The folder that holds those of every version of Maleficium.
    pub folder: String,
    /// The space they take on the disk.
    pub bytes: u64,
}

/// What [`remove`] would delete now, or why it would not, for the user.
pub fn removable(engine: &EngineCfg) -> Result<TexRemoval, String> {
    let (folder, installs) = claim(engine)?;
    let mut bytes = 0;
    for path in installs.iter().flat_map(Claimed::paths) {
        bytes += space(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    }
    Ok(TexRemoval {
        folder: folder.to_string_lossy().into_owned(),
        bytes,
    })
}

/// Deletes the TeX files of every version of Maleficium, and what a stopped
/// install left of them. Each folder is renamed first, so one that is there
/// stays complete. An error is for the user.
pub fn remove(engine: &EngineCfg) -> Result<(), String> {
    let (_, installs) = claim(engine)?;
    for install in &installs {
        delete(&install.part())?;
        delete(&install.tmp())?;
    }
    for install in &installs {
        match std::fs::rename(&install.dir, install.tmp()) {
            Err(e) if e.kind() != ErrorKind::NotFound => {
                return Err(format!("cannot rename {}: {e}", install.dir.display()));
            }
            _ => {}
        }
    }
    installs.iter().try_for_each(|i| delete(&i.tmp()))
}

/// The folder of one pin and what the engine keeps beside it, which no install
/// changes and no run reads while this is held.
struct Claimed {
    dir: PathBuf,
    _lock: File,
}

impl Claimed {
    fn part(&self) -> PathBuf {
        beside(&self.dir, ".zip.part")
    }

    fn tmp(&self) -> PathBuf {
        beside(&self.dir, ".tmp")
    }

    fn paths(&self) -> [PathBuf; 3] {
        [self.dir.clone(), self.part(), self.tmp()]
    }
}

fn beside(dir: &Path, suffix: &str) -> PathBuf {
    let mut name = dir.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

/// The pin that the folder, download or half unpacked folder `name` is of.
fn pin_of(name: &str) -> Option<&str> {
    let (id, rest) = name.split_at_checked(ID_LEN)?;
    let is_id = id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    (is_id && matches!(rest, "" | ".zip.part" | ".tmp")).then_some(id)
}

/// The shared folder and every install in it, each locked. Refused in a folder
/// the user named, and while an install or a run needs the files.
fn claim(engine: &EngineCfg) -> Result<(&Path, Vec<Claimed>), String> {
    let folder = engine.tex.parent().filter(|_| engine.tex_pinned);
    let folder = folder.ok_or_else(|| {
        format!(
            "Maleficium was started with a TeX folder of your own, {}, and never deletes that.",
            engine.tex.display()
        )
    })?;
    let failed = |path: &Path, e| format!("cannot read {}: {e}", path.display());
    let mut pins = BTreeSet::new();
    match std::fs::read_dir(folder) {
        Ok(entries) => {
            for entry in entries {
                let name = entry.map_err(|e| failed(folder, e))?.file_name();
                pins.extend(name.to_str().and_then(pin_of).map(str::to_owned));
            }
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(failed(folder, e)),
    }
    if pins.is_empty() {
        return Err(String::from("There are no TeX files to remove."));
    }
    let mut installs = Vec::new();
    for pin in pins {
        let dir = folder.join(pin);
        if dir.is_symlink() {
            let dir = dir.display();
            return Err(format!(
                "{dir} is a link, which Maleficium did not make and does not follow."
            ));
        }
        let path = beside(&dir, ".lock");
        let lock = lock_file(&path).map_err(|e| failed(&path, e))?;
        match lock.try_lock() {
            Ok(()) => installs.push(Claimed { dir, _lock: lock }),
            Err(TryLockError::WouldBlock) => {
                return Err(String::from(
                    "Maleficium is using or installing the TeX files right now. Try again once that has ended.",
                ));
            }
            Err(TryLockError::Error(e)) => return Err(failed(&path, e)),
        }
    }
    Ok((folder, installs))
}

/// The space that the file or the flat folder at `path` takes, in blocks of
/// 4 KiB. Nothing there takes none.
fn space(path: &Path) -> std::io::Result<u64> {
    let of = |len: u64| len.next_multiple_of(4096);
    let meta = match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(0),
        found => found?,
    };
    if !meta.is_dir() {
        return Ok(of(meta.len()));
    }
    std::fs::read_dir(path)?.try_fold(0, |sum, entry| Ok(sum + of(entry?.metadata()?.len())))
}

/// Deletes the file or folder at `path`, if there is one.
fn delete(path: &Path) -> Result<(), String> {
    let deleted = match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(e) => Err(e),
    };
    match deleted {
        Err(e) if e.kind() != ErrorKind::NotFound => {
            Err(format!("cannot delete {}: {e}", path.display()))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An engine whose pinned folder is in the empty scratch folder `name`.
    fn engine_in(name: &str) -> (PathBuf, EngineCfg) {
        let data = crate::test_scratch::dir(name);
        let _ = std::fs::remove_dir_all(&data);
        let engine = EngineCfg {
            tex: pinned(Some(data.clone())),
            tex_pinned: true,
            ..Default::default()
        };
        (data.join("maleficium-tex"), engine)
    }

    fn names(dir: &Path) -> BTreeSet<String> {
        let name = |e: std::io::Result<std::fs::DirEntry>| e.unwrap().file_name();
        let entries = std::fs::read_dir(dir).unwrap().map(name);
        entries.map(|n| n.into_string().unwrap()).collect()
    }

    /// The pinned install, one of another pin that was stopped, and what is
    /// nobody's of the two.
    fn fill(all: &Path, engine: &EngineCfg) {
        let old = all.join("0123456789abcdef");
        for dir in [&engine.tex, &beside(&old, ".tmp"), &all.join("my fonts")] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join("a.sty"), "x").unwrap();
        }
        std::fs::write(beside(&old, ".zip.part"), vec![0; 5000]).unwrap();
        std::fs::write(all.join("0123456789abcdef.txt"), "").unwrap();
    }

    #[test]
    fn a_removal_takes_every_install_and_nothing_else() {
        let (all, engine) = engine_in("tex-remove");
        let none = "There are no TeX files to remove.";
        assert_eq!(removable(&engine).unwrap_err(), none);
        fill(&all, &engine);
        let told = removable(&engine).unwrap();
        assert_eq!(told.folder, all.to_string_lossy());
        assert_eq!(told.bytes, 4 * 4096);

        remove(&engine).unwrap();
        assert!(to_install(&engine.tex).is_some());
        let left = names(&all).into_iter().filter(|n| !n.ends_with(".lock"));
        assert_eq!(
            left.collect::<Vec<_>>(),
            ["0123456789abcdef.txt", "my fonts"]
        );
        assert_eq!(remove(&engine).unwrap_err(), none);
    }

    #[test]
    fn a_removal_is_refused_while_the_files_are_needed_or_not_ours() {
        let (all, engine) = engine_in("tex-refuse");
        fill(&all, &engine);
        let refused = |engine: &EngineCfg, why: &str| {
            for said in [removable(engine).map(drop), remove(engine)] {
                let said = said.unwrap_err();
                assert!(said.contains(why), "{said}");
            }
            let there = names(&all);
            assert!(there.contains("0123456789abcdef.zip.part"), "{there:?}");
            assert!(engine.tex.join("a.sty").is_file());
        };
        let named = EngineCfg {
            tex_pinned: false,
            ..engine.clone()
        };
        refused(&named, "never deletes");

        let run = ensure(&engine, &CancelToken::new(), &mut |_| {}).unwrap();
        refused(&engine, "using or installing");
        drop(run);

        // As another process holds them, for a run and for an install.
        let run = lock_file(&beside(&engine.tex, ".lock")).unwrap();
        run.lock_shared().unwrap();
        refused(&engine, "using or installing");
        drop(run);
        let install = lock_file(&all.join("0123456789abcdef.lock")).unwrap();
        install.lock().unwrap();
        refused(&engine, "using or installing");
        drop(install);
        remove(&engine).unwrap();
    }

    /// A link to the files, as of a user who keeps them on another disk.
    #[cfg(unix)]
    #[test]
    fn a_link_in_the_place_of_the_files_is_refused() {
        let (all, engine) = engine_in("tex-link");
        let own = all.join("own");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::write(own.join("a.sty"), "").unwrap();
        std::os::unix::fs::symlink(&own, &engine.tex).unwrap();
        assert!(remove(&engine).unwrap_err().contains("is a link"));
        assert!(engine.tex.join("a.sty").is_file());
    }

    #[test]
    fn the_folder_is_named_by_the_pin_and_lacks_what_is_not_a_file_in_it() {
        let data = crate::test_scratch::dir("tex-folder");
        let _ = std::fs::remove_dir_all(&data);
        let tex = pinned(Some(data.clone()));
        assert_eq!(tex, data.join("maleficium-tex").join(&SHA256[..16]));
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
