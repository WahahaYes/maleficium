//! Filesystem operations on an open project. Every op resolves
//! its path against the project's root and rejects escapes before touching
//! the fs.

use std::io::{ErrorKind::NotFound, Seek, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use typed_path::{Utf8UnixPath, Utf8UnixPathBuf};

use crate::history::{RevisionSkipReason, Store};
use crate::live::Live;
use crate::mainfile::MainFile;
use crate::watch::OwnWrites;
use crate::{Dirs, RootId, Unsaved, guard, roots};

/// Entry kind for directory listings.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FileEntry {
    pub name: String,
    pub entry_type: String,
}

/// Names never shown in listings (build artifacts + trash).
pub(crate) fn is_hidden_name(name: &str) -> bool {
    const SUFFIX: &[&str] = &[".aux", ".log", ".fls", ".fdb_latexmk", ".synctex.gz"];
    name == "out"
        || name.starts_with('.') && name != ".gitignore"
        || SUFFIX.iter().any(|s| name.ends_with(s))
}

/// An open project: its id, its canonical folder, the app's dirs, its live index,
/// its main file and the session's unsaved texts. Clones are the same project.
/// Other crates get one from [`Project::open`] and [`Project::reopen`] alone, so its
/// folder was granted.
#[derive(Clone)]
pub struct Project {
    pub(crate) id: RootId,
    pub(crate) root: Arc<Path>,
    pub(crate) dirs: Arc<Dirs>,
    pub(crate) live: Arc<Mutex<Live>>,
    /// Locked before the index, never under it.
    pub(crate) main: Arc<Mutex<MainFile>>,
    pub(crate) unsaved: Unsaved,
}

impl Project {
    /// The one at the folder `path`, whose files show the texts of `unsaved`.
    pub fn open(path: &str, dirs: &Dirs, unsaved: &Unsaved) -> Result<Self, String> {
        Ok(Self::at(guard::canonical_root(path)?, dirs, unsaved))
    }

    /// The one remembered as `id`, if its folder still has that id.
    pub fn reopen(id: RootId, dirs: &Dirs, unsaved: &Unsaved) -> Result<Self, String> {
        Ok(Self::at(roots::remembered(id, dirs)?, dirs, unsaved))
    }

    /// Remembers it as used now, for a later [`Project::reopen`].
    pub fn remember(&self) -> Result<(), String> {
        roots::remember(self, None)
    }

    /// The one at `root`, a canonical folder. Its index is read on first use.
    pub(crate) fn at(root: PathBuf, dirs: &Dirs, unsaved: &Unsaved) -> Self {
        Self {
            id: RootId::of(&root),
            root: root.into(),
            dirs: Arc::new(dirs.clone()),
            live: Default::default(),
            main: Default::default(),
            unsaved: unsaved.clone(),
        }
    }
    pub fn id(&self) -> RootId {
        self.id
    }
    pub fn root(&self) -> &Path {
        &self.root
    }
    pub fn dirs(&self) -> &Dirs {
        &self.dirs
    }
}

/// `path`, joined on `root` and canonicalized: refused when it does not exist
/// or lies outside `root`.
pub(crate) fn inside(root: &Path, path: &Path) -> Result<PathBuf, String> {
    let canon = guard::canonicalize(&root.join(path))
        .map_err(|e| format!("forbidden path (unresolvable): {}: {}", path.display(), e))?;
    if !canon.starts_with(root) {
        return Err(format!(
            "forbidden path (outside project): {}",
            path.display()
        ));
    }
    Ok(canon)
}

/// Resolve `candidate` inside the project: rejects NUL, requires the
/// canonicalized path to sit under its root.
pub fn resolve_in(p: &Project, candidate: &str) -> Result<PathBuf, String> {
    guard::reject_empty_nul(candidate)?;
    inside(&p.root, Path::new(candidate))
}

/// Resolve the folder entry `candidate` names, there or not: its folder must
/// resolve inside the root, and its last name stays as it is, so a link is the
/// link itself and never what it leads to.
fn resolve_entry(p: &Project, candidate: &str) -> Result<PathBuf, String> {
    guard::reject_empty_nul(candidate)?;
    let path = Path::new(candidate);
    let (parent, name) = path
        .parent()
        .zip(path.file_name())
        .ok_or_else(|| format!("forbidden path (names no file): {}", candidate))?;
    Ok(inside(&p.root, parent)?.join(name))
}

/// Whether the folder of `entry` lists its very name. A disk that ignores letter
/// case also finds a file by names that it does not list.
fn is_listed(entry: &Path) -> bool {
    let names = entry.parent().and_then(|dir| std::fs::read_dir(dir).ok());
    names.is_some_and(|names| {
        (names.flatten()).any(|listed| Some(&*listed.file_name()) == entry.file_name())
    })
}

/// [`resolve_entry`], with the name the entry has on disk: `candidate` may spell
/// it in another letter case or as a Windows short name. A name the folder lists
/// stays as it is, and so does a link's: canonicalizing would follow it.
fn resolve_own_entry(p: &Project, candidate: &str) -> Result<PathBuf, String> {
    let entry = resolve_entry(p, candidate)?;
    if is_listed(&entry) || entry.is_symlink() {
        return Ok(entry);
    }
    let own = guard::canonicalize(&entry).ok();
    Ok(own
        .filter(|own| own.parent() == entry.parent())
        .unwrap_or(entry))
}

/// `rel` with the names its folders and its file have on disk, and as it is when
/// it leads nowhere in the project.
pub(crate) fn own_rel(p: &Project, rel: &Utf8UnixPath) -> Utf8UnixPathBuf {
    resolve_own_entry(p, rel.as_str())
        .and_then(|abs| rel_to(&p.root, &abs))
        .unwrap_or_else(|_| rel.to_owned())
}

/// Whether a file, a folder or a link, broken ones included, is at `abs`.
pub(crate) fn occupied(abs: &Path) -> bool {
    std::fs::symlink_metadata(abs).is_ok()
}

/// Refuses to move something to `abs` over what is there.
fn check_free(abs: &Path, rel: &str) -> Result<(), String> {
    if occupied(abs) {
        return Err(format!("{rel} already exists: move or rename it first"));
    }
    Ok(())
}

/// `path` relative to `base`, `/`-separated on every OS. Refuses a path
/// outside `base` and one that is not UTF-8.
pub fn rel_to(base: &Path, path: &Path) -> Result<Utf8UnixPathBuf, String> {
    let rel = path
        .strip_prefix(base)
        .map_err(|_| format!("{} is outside {}", path.display(), base.display()))?;
    rel.components()
        .map(|c| match c {
            Component::Normal(s) => s
                .to_str()
                .ok_or_else(|| format!("{} is not a UTF-8 path", path.display())),
            _ => Err(format!("{} is not a plain relative path", path.display())),
        })
        .collect()
}

/// An OS path as text. Refuses one that is not
/// UTF-8.
pub(crate) fn path_text(path: &Path) -> Result<&str, String> {
    path.to_str()
        .ok_or_else(|| format!("{} is not a UTF-8 path", path.display()))
}

/// The folder of the project-relative `main_rel` (empty at the root).
pub fn main_dir(main_rel: &Utf8UnixPath) -> &Utf8UnixPath {
    main_rel.parent().unwrap_or(Utf8UnixPath::new(""))
}

/// Refuses, when `windows`, what a project-relative input cannot hold there: a
/// `\`, which would read as a separator where project paths use `/`, a `:`,
/// which names a drive or a hidden stream of the file before it, and a name
/// that ends in a dot or a space, which Windows drops.
pub(crate) fn check_spelling(rel: &str, windows: bool) -> Result<(), String> {
    if !windows {
        return Ok(());
    }
    if rel.contains('\\') {
        return Err(format!("project paths use '/' separators: {rel}"));
    }
    if rel.contains(':') {
        return Err(format!("a file name cannot hold ':' on Windows: {rel}"));
    }
    if rel
        .split('/')
        .any(|name| name.ends_with(['.', ' ']) && name != "." && name != "..")
    {
        return Err(format!(
            "a file name cannot end with a dot or a space on Windows: {rel}"
        ));
    }
    Ok(())
}

/// A caller's project-relative path, checked by [`check_spelling`] for this OS
/// and without its `.` and empty segments. An absolute path and a `..` are
/// refused, so one file has one spelling.
pub(crate) fn project_path(rel: &str) -> Result<Utf8UnixPathBuf, String> {
    check_spelling(rel, cfg!(windows))?;
    if rel.starts_with('/') || rel.split('/').any(|s| s == "..") {
        return Err(format!(
            "forbidden path (not relative to the project): {rel}"
        ));
    }
    Ok(rel.split('/').filter(|s| !matches!(*s, "" | ".")).collect())
}

/// A project-relative path as the operations take it, checked by
/// [`project_path`] as it is parsed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, schemars::JsonSchema, TS)]
#[schemars(
    inline,
    description = "A path relative to the project, with `/` and no `..`."
)]
pub struct Rel(
    #[ts(as = "String")]
    #[schemars(with = "String")]
    Utf8UnixPathBuf,
);

impl<'de> Deserialize<'de> for Rel {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let rel = String::deserialize(d)?;
        project_path(&rel)
            .map(Rel)
            .map_err(serde::de::Error::custom)
    }
}

impl std::ops::Deref for Rel {
    type Target = Utf8UnixPath;
    fn deref(&self) -> &Utf8UnixPath {
        &self.0
    }
}

impl From<Rel> for Utf8UnixPathBuf {
    fn from(rel: Rel) -> Self {
        rel.0
    }
}

/// Where the project's deleted files are: each at its token,
/// `<when it was deleted>/<its path in the project>`.
fn trash_home(p: &Project) -> PathBuf {
    let all = p.dirs.data().join("maleficium-trash");
    all.join(p.id.to_string())
}

/// The project file a [`trash_file`] token names.
pub fn trashed_rel(token: &str) -> Option<Utf8UnixPathBuf> {
    project_path(token.split_once('/')?.1).ok()
}

/// Move a project file to the app-local trash home, a link as the link itself.
/// `confirm` repeats `rel`; a call without it is refused, naming the value to
/// pass. Returns the token [`undo_trash`] takes.
pub fn trash_file(
    p: &Project,
    own: &OwnWrites,
    rel: &Utf8UnixPath,
    confirm: Option<&Utf8UnixPath>,
) -> Result<String, String> {
    let abs = resolve_own_entry(p, rel.as_str())?;
    if confirm != Some(rel) {
        return Err(format!(
            "confirm needed: call again with confirm set to {rel}"
        ));
    }
    if !abs.is_symlink() && !abs.is_file() {
        return Err(format!("not a file: {rel}"));
    }
    let mut own = own.changing(p, &[&abs])?;
    let home = trash_home(p);
    // The time only has to be free: two deletes can share a millisecond.
    let at = (crate::now_ms()..)
        .find(|at| !occupied(&home.join(at.to_string())))
        .ok_or("no free name in the trash")?;
    let token = format!("{at}/{}", rel_to(&p.root, &abs)?);
    move_file(&abs, &home.join(&token), "delete")?;
    own.mark_removed(&abs);
    Ok(token)
}

/// Moves `from` to the free place `to`, a link as the link, and makes the folders
/// it lacks. On another volume that is a copy and a delete, and one that fails
/// leaves `from` alone and nothing at `to`. `what` names the step in an error.
fn move_file(from: &Path, to: &Path, what: &str) -> Result<(), String> {
    let undone = |e| {
        // necro-allow rust/swallowed-error: the caller gets the first error; a copy that cannot be removed stays beside the untouched original
        let _ = std::fs::remove_file(to);
        e
    };
    let copy = || {
        #[cfg(unix)]
        if from.is_symlink() {
            return std::os::unix::fs::symlink(std::fs::read_link(from)?, to);
        }
        let mut original = std::fs::File::open(from)?;
        // Refused when `to` is taken, so what is there from here on is this copy.
        let mut copy = std::fs::File::create_new(to)?;
        let copied = std::io::copy(&mut original, &mut copy);
        copied.and_then(|_| sync(&copy)).map_err(undone)
    };
    let moved = std::fs::create_dir_all(to.parent().unwrap_or(to)).and_then(|()| {
        match std::fs::rename(from, to) {
            // Making a link again takes a privilege on Windows.
            Err(_) if !(cfg!(windows) && from.is_symlink()) => {
                copy()?;
                match std::fs::remove_file(from) {
                    Err(e) if e.kind() != NotFound => Err(undone(e)),
                    _ => Ok(()),
                }
            }
            moved => moved,
        }
    });
    moved.map_err(|e| format!("{what} failed: {e}"))
}

/// Has the disk take all that was written to `file`: a full network disk may say
/// so only here.
pub(crate) fn sync(file: &std::fs::File) -> std::io::Result<()> {
    let synced = file.sync_all();
    // On macOS that asks the drive to empty its cache, which some network disks
    // refuse.
    #[cfg(target_os = "macos")]
    if let Err(e) = &synced
        && matches!(
            e.raw_os_error(),
            Some(libc::ENOTSUP | libc::ENOTTY | libc::EINVAL)
        )
    {
        use std::os::fd::AsRawFd;
        // SAFETY: a plain syscall on a file that is open.
        return match unsafe { libc::fsync(file.as_raw_fd()) } {
            0 => Ok(()),
            _ => Err(std::io::Error::last_os_error()),
        };
    }
    synced
}

/// What the file at `abs` holds; none when there is no file.
pub(crate) fn read_there(abs: &Path) -> std::io::Result<Option<Vec<u8>>> {
    match std::fs::read(abs) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Writes `new` over the project file `rel`, in place, so it keeps its mode,
/// group and links. Refused unless the file holds `old`, none for no file; one
/// that holds `new` already is not written, and one that does not open is left as
/// it is. When the write fails the file gets `old` back, or the error says that it
/// did not.
pub(crate) fn write_over(
    p: &Project,
    own: &OwnWrites,
    rel: &str,
    old: Option<&[u8]>,
    new: &[u8],
) -> Result<(), String> {
    let abs = resolve_write(p, rel)?;
    let mut own = own.changing(p, &[&abs])?;
    let now = read_there(&abs).map_err(|e| format!("cannot read {rel}: {e}"))?;
    if now.as_deref() != Some(new) {
        if now.as_deref() != old {
            return Err(format!("{rel} changed on disk and was not written"));
        }
        // Never makes a file over one that came since the read, nor makes one
        // again that has gone.
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(old.is_none())
            .open(&abs)
            .map_err(|e| format!("write failed, nothing was written: {rel}: {e}"))?;
        let mut put = |bytes: &[u8]| {
            file.set_len(0)?;
            file.rewind()?;
            file.write_all(bytes)
        };
        if let Err(e) = put(new) {
            let back = put(old.unwrap_or_default());
            drop(file);
            let back = back.and_then(|()| match old {
                Some(_) => Ok(()),
                None => std::fs::remove_file(&abs),
            });
            own.mark_settled(&abs);
            let state = match back {
                Ok(()) => "it is as it was",
                Err(_) => "only a part of it may be there: look in its history",
            };
            return Err(format!("write failed, {state}: {rel}: {e}"));
        }
    }
    own.mark_written(&abs, new);
    Ok(())
}

/// Where the deleted file `rel` goes back to. Refused while something is there,
/// and when its folder leads out of the project by now.
fn free_place(p: &Project, rel: &Utf8UnixPath) -> Result<PathBuf, String> {
    let place = guard::resolved(&p.root.join(rel.as_str()));
    if !place.starts_with(&p.root) {
        return Err(format!("forbidden path (outside project): {rel}"));
    }
    check_free(&place, rel.as_str())?;
    Ok(place)
}

/// A deleted file that [`undo_trash`] can restore.
#[derive(Debug, Clone, Serialize, TS)]
pub struct TrashEntry {
    /// What [`undo_trash`] takes to restore it.
    pub token: String,
    /// Its project-relative path.
    #[ts(as = "String")]
    pub rel: Utf8UnixPathBuf,
}

/// Every file in the trash of the project, the last deleted first.
fn trashed(p: &Project) -> Result<Vec<TrashEntry>, String> {
    let home = trash_home(p);
    let deletes = match std::fs::read_dir(&home) {
        Ok(deletes) => deletes,
        Err(e) if e.kind() == NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("trash unreadable: {e}")),
    };
    let mut times: Vec<u64> = deletes
        .filter_map(|at| at.ok()?.file_name().to_str()?.parse().ok())
        .collect();
    times.sort_unstable_by(|a, b| b.cmp(a));
    let entry = |at: u64| {
        // Each delete has one file, down its folders.
        let mut file = home.join(at.to_string());
        while file.symlink_metadata().ok()?.is_dir() {
            file = std::fs::read_dir(file).ok()?.next()?.ok()?.path();
        }
        let token = rel_to(&home, &file).ok()?.into_string();
        let rel = trashed_rel(&token)?;
        Some(TrashEntry { token, rel })
    };
    Ok(times.into_iter().filter_map(entry).collect())
}

/// The project's deleted files that can be restored, the last deleted first.
/// Left out are those whose place is taken or leads out of the project.
pub fn list_trash(p: &Project) -> Result<Vec<TrashEntry>, String> {
    let mut found = trashed(p)?;
    found.retain(|entry| free_place(p, &entry.rel).is_ok());
    Ok(found)
}

/// Restore the file a [`trash_file`] token names to its original path, which
/// is returned. Refused while something else is there.
pub fn undo_trash(p: &Project, own: &OwnWrites, token: &str) -> Result<String, String> {
    // Only a file that is listed: a token could name what a link in the trash leads to.
    let mut found = trashed(p)?.into_iter();
    let entry = found.find(|entry| entry.token == token);
    let TrashEntry { rel, .. } = entry.ok_or("this file is not in the trash")?;
    let mut own = own.changing(p, &[&guard::resolved(&p.root.join(rel.as_str()))])?;
    let place = free_place(p, &rel)?;
    move_file(&trash_home(p).join(token), &place, "restore")?;
    // The folders it lacked are ours too.
    for at in place.ancestors().take_while(|at| **at != *p.root) {
        own.mark_settled(at);
    }
    Ok(rel_to(&p.root, &place)?.into_string())
}

/// List one directory level, sorted dirs-first. Hidden/build names skipped.
pub fn list_dir(p: &Project, rel: &Utf8UnixPath) -> Result<Vec<FileEntry>, String> {
    let dir = if rel.as_str().is_empty() || rel.as_str() == "." {
        p.root.to_path_buf()
    } else {
        resolve_in(p, rel.as_str())?
    };
    if !dir.is_dir() {
        return Err(format!("not a directory: {}", rel));
    }
    let mut out = Vec::new();
    let entries = std::fs::read_dir(&dir).map_err(|e| format!("list failed: {}", e))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("list failed: {}", e))?;
        let name = entry.file_name().to_string_lossy().to_string();
        if is_hidden_name(&name) {
            continue;
        }
        let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
        out.push(FileEntry {
            name,
            entry_type: if is_dir {
                "dir".to_string()
            } else {
                "file".to_string()
            },
        });
    }
    out.sort_by(|a, b| {
        let ad = i32::from(a.entry_type == "dir");
        let bd = i32::from(b.entry_type == "dir");
        bd.cmp(&ad).then_with(|| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.name.cmp(&b.name))
        })
    });
    Ok(out)
}

/// Read a project file as UTF-8 text.
pub fn read_text(p: &Project, rel: &Utf8UnixPath) -> Result<String, String> {
    let abs = resolve_in(p, rel.as_str())?;
    std::fs::read_to_string(&abs).map_err(|e| format!("read failed: {}", e))
}

/// Resolve `candidate` for writing: what is there resolves strictly (symlinks
/// followed, must stay under the root); a missing one is its name in its
/// canonicalized folder, so a write never lands through a symlink that points
/// outside the project. A symlink to nothing is refused: a write would create its
/// target. Parents must exist: writes never create them.
pub fn resolve_write(p: &Project, candidate: &str) -> Result<PathBuf, String> {
    let entry = resolve_entry(p, candidate)?;
    if occupied(&entry) {
        return resolve_in(p, candidate);
    }
    Ok(entry)
}

/// Read a project file as bytes (previews go through here; text reads use
/// `read_text`).
pub fn read_bytes(p: &Project, rel: &Utf8UnixPath) -> Result<Vec<u8>, String> {
    let abs = resolve_in(p, rel.as_str())?;
    std::fs::read(&abs).map_err(|e| format!("read failed: {}", e))
}

/// A file was saved. What it holds is for the log: a client gets null.
#[derive(Debug, Clone, PartialEq, Eq, TS)]
#[ts(as = "()")]
pub struct Saved {
    /// Why its text is not in history, as the end of a sentence about the
    /// file.
    pub lost: Option<String>,
}

impl Serialize for Saved {
    fn serialize<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_unit()
    }
}

/// Save a buffer in one call: keep the content it replaces in history, write,
/// and snapshot a revision. Refused when the disk holds something other than
/// `base`, what the buffer last synced, or the new bytes; with no `base` it
/// only creates, and a new file gets no revision. A missing file writes fresh.
/// A file that is there but cannot be read is left alone.
pub fn save(
    p: &Project,
    own: &OwnWrites,
    rel: &Utf8UnixPath,
    bytes: &[u8],
    base: Option<&[u8]>,
) -> Result<Saved, String> {
    let current = read_there(&resolve_write(p, rel.as_str())?)
        .map_err(|e| format!("cannot read what the save would replace: {e}"))?;
    let replaced = current.as_deref().filter(|cur| *cur != bytes);
    match (base, replaced) {
        (None, Some(_)) => return Err(format!("{rel} already exists")),
        (Some(want), Some(cur)) if cur != want => {
            return Err("changed on disk: reload or keep your edits first".to_string());
        }
        _ => {}
    }
    let store = Store::of(p);
    if let Some(replaced) = replaced {
        // necro-allow rust/swallowed-error: the text that replaces it cannot be kept either, and the log says so
        let _ = store.keep(rel.as_str(), replaced);
    }
    write_over(p, own, rel.as_str(), current.as_deref(), bytes)?;
    if current.is_none() && base.is_none() {
        return Ok(Saved { lost: None });
    }
    let kept = store.keep(rel.as_str(), bytes);
    Ok(Saved {
        lost: kept.err().and_then(RevisionSkipReason::lost),
    })
}

/// Rename within the project, a link as the link itself. Both sides stay
/// confined, and nothing is replaced.
pub fn rename_path(
    p: &Project,
    own: &OwnWrites,
    old_rel: &Utf8UnixPath,
    new_rel: &Utf8UnixPath,
) -> Result<(), String> {
    let from = resolve_own_entry(p, old_rel.as_str())?;
    let to = resolve_entry(p, new_rel.as_str())?;
    let mut own = own.changing(p, &[&from, &to])?;
    // Where the disk ignores letter case, `to` can be another spelling of `from`.
    let respells = from == to
        || !(from.is_symlink() || to.is_symlink())
            && !is_listed(&to)
            && same_file::is_same_file(&from, &to).unwrap_or(false);
    if !respells {
        check_free(&to, new_rel.as_str())?;
    }
    std::fs::rename(&from, &to).map_err(|e| format!("rename failed: {}", e))?;
    own.mark_removed(&from);
    own.mark_settled(&to);
    Ok(())
}

/// Stat of a project file. One that is missing, unreadable or outside the
/// project reads as absent (`None`).
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FileStat {
    pub size: u64,
    /// When it was last written, in epoch milliseconds.
    pub mtime_ms: u64,
    pub is_dir: bool,
}

/// When a file was last written, in epoch milliseconds: 0 when the disk does
/// not say.
pub(crate) fn mtime_ms(meta: &std::fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        // Saturates: u64 milliseconds last 584 million years.
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// What is at `rel`: none when nothing is, or when it lies outside the project.
/// Fails when that cannot be told, as in a folder that cannot be read.
pub fn stat_path(p: &Project, rel: &Utf8UnixPath) -> Result<Option<FileStat>, String> {
    use std::io::ErrorKind::{NotADirectory, NotFound};
    let stat = guard::canonicalize(&p.root.join(rel.as_str())).and_then(|abs| {
        let inside = abs.starts_with(&p.root);
        inside.then(|| std::fs::metadata(&abs)).transpose()
    });
    match stat {
        Ok(m) => Ok(m.map(|m| FileStat {
            size: m.len(),
            mtime_ms: mtime_ms(&m),
            is_dir: m.is_dir(),
        })),
        Err(e) if matches!(e.kind(), NotFound | NotADirectory) => Ok(None),
        Err(e) => Err(format!("stat failed: {rel}: {e}")),
    }
}
