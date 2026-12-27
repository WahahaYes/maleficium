//! Filesystem operations on an open project. Every op resolves
//! its path against the project's root and rejects escapes before touching
//! the fs.

use std::ffi::OsStr;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use typed_path::{Utf8UnixPath, Utf8UnixPathBuf};

use crate::history::{RevisionSkipReason, Store};
use crate::live::Live;
use crate::mainfile::MainFile;
use crate::watch::{Changing, OwnWrites};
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
    const EXACT: &[&str] = &[".git", ".maleficium-trash", "out"];
    const SUFFIX: &[&str] = &[".aux", ".log", ".fls", ".fdb_latexmk", ".synctex.gz"];
    if EXACT.contains(&name) {
        return true;
    }
    if name.starts_with('.') && name != ".gitignore" {
        return true;
    }
    SUFFIX.iter().any(|s| name.ends_with(s))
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
pub fn inside(root: &Path, path: &Path) -> Result<PathBuf, String> {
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

/// [`resolve_entry`], with the name the entry has on disk: `candidate` may spell
/// it in another letter case or as a Windows short name. A name the folder lists
/// stays as it is, and so does a link's: canonicalizing would follow it.
fn resolve_own_entry(p: &Project, candidate: &str) -> Result<PathBuf, String> {
    let entry = resolve_entry(p, candidate)?;
    let (folder, name) = (entry.parent(), entry.file_name());
    let listed = folder
        .and_then(|folder| std::fs::read_dir(folder).ok())
        .is_some_and(|mut names| names.any(|e| e.is_ok_and(|e| Some(&*e.file_name()) == name)));
    if listed || entry.is_symlink() {
        return Ok(entry);
    }
    let own = guard::canonicalize(&entry).ok();
    Ok(own.filter(|own| own.parent() == folder).unwrap_or(entry))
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

/// An OS path as text with `/` separators on every OS, for URLs.
pub(crate) fn path_url(path: &Path) -> Result<String, String> {
    Ok(path_text(path)?
        .chars()
        .map(|c| if std::path::is_separator(c) { '/' } else { c })
        .collect())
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
/// [`project_path`] as it is parsed. The default is the project's own folder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, schemars::JsonSchema, TS)]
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

/// App-scoped trash home for one root.
fn trash_home(p: &Project) -> PathBuf {
    p.dirs
        .data()
        .join("maleficium-trash")
        .join(p.id.to_string())
}

/// Escape one path component so `__` in the entry name is only ever a
/// separator: `%` -> `%25`, then `_` -> `%5F`.
fn escape_component(s: &str) -> String {
    s.replace('%', "%25").replace('_', "%5F")
}

fn unescape_component(s: &str) -> Option<String> {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find(['%', '_']) {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let (ch, t) = if let Some(t) = tail.strip_prefix("%5F") {
            ('_', t)
        } else {
            ('%', tail.strip_prefix("%25")?)
        };
        out.push(ch);
        rest = t;
    }
    out.push_str(rest);
    Some(out)
}

/// `<base>__<c1>__<c2>...__<ms>`, every component escaped.
fn trash_name(rel: &str, stamp: u64) -> String {
    let comps: Vec<String> = rel.split('/').map(escape_component).collect();
    let base = comps.last().map_or("", String::as_str);
    format!("{base}__{}__{stamp}", comps.join("__"))
}

/// The project-relative path and the stamp a trash entry's name holds, read by
/// the name rules of the running OS (`windows`).
fn split_trash_name(name: &str, windows: bool) -> Option<(String, u64)> {
    let parts: Vec<&str> = name.split("__").collect();
    let [base, comps @ .., stamp] = parts.as_slice() else {
        return None;
    };
    if !stamp.bytes().all(|b| b.is_ascii_digit()) || comps.last() != Some(base) {
        return None;
    }
    let stamp = stamp.parse().ok()?;
    let comps: Vec<String> = comps
        .iter()
        .map(|c| unescape_component(c))
        .collect::<Option<_>>()?;
    let bad = |c: &String| {
        matches!(&**c, "" | "." | "..")
            || c.contains(['/', '\0'])
            || check_spelling(c, windows).is_err()
    };
    (!comps.iter().any(bad)).then(|| (comps.join("/"), stamp))
}

/// The project file a [`trash_file`] token names.
pub fn trashed_rel(token: &str) -> Option<Utf8UnixPathBuf> {
    split_trash_name(token, cfg!(windows)).map(|(rel, _)| rel.into())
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
        return Err(format!("not a file: {}", rel));
    }
    let home = trash_home(p);
    std::fs::create_dir_all(&home).map_err(|e| format!("trash home unreachable: {}", e))?;
    let own_rel = rel_to(&p.root, &abs)?;
    let mut own = own.changing(p, &[&abs])?;
    // The stamp only has to be free: two deletes can share a millisecond.
    let token = (crate::now_ms()..)
        .map(|stamp| trash_name(own_rel.as_str(), stamp))
        .find(|token| !occupied(&home.join(token)))
        .ok_or("no free name in the trash")?;
    move_file(&abs, &home.join(&token), "trash copy")?;
    own.mark_removed(&abs);
    Ok(token)
}

/// Moves `from` to `to`, by copy and delete when a rename cannot (another
/// volume), a link always as a link; `what` names the step in an error.
fn move_file(from: &Path, to: &Path, what: &str) -> Result<(), String> {
    match std::fs::rename(from, to) {
        Ok(()) => Ok(()),
        // Making a link again takes a privilege on Windows.
        Err(e) if cfg!(windows) && from.is_symlink() => Err(e),
        Err(_) => copy_then_remove(from, to),
    }
    .map_err(|e| format!("{what} failed: {e}"))
}

/// Copies `from` to the free name `to`, then removes it. A step that fails
/// leaves `from` alone and nothing at `to`.
fn copy_then_remove(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    if from.is_symlink() {
        std::os::unix::fs::symlink(std::fs::read_link(from)?, to)?;
        return finish_move(from, to);
    }
    let bytes = std::fs::read(from)?;
    // Refused when `to` is taken, so what is there from here on is this copy.
    let mut copy = std::fs::File::create_new(to)?;
    let written = copy.write_all(&bytes).and_then(|()| sync(&copy));
    drop(copy);
    or_remove(to, written)?;
    finish_move(from, to)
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

/// Removes `from`, whose copy is at `to`, or that copy when `from` is there to
/// stay.
fn finish_move(from: &Path, to: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(from) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => or_remove(to, Err(e)),
        _ => Ok(()),
    }
}

/// `done`, with the copy just made at `made` removed when it is an error.
fn or_remove(made: &Path, done: std::io::Result<()>) -> std::io::Result<()> {
    if done.is_err() {
        // necro-allow rust/swallowed-error: the caller gets the first error; a copy that cannot be removed stays beside the untouched original
        let _ = std::fs::remove_file(made);
    }
    done
}

/// What the file at `abs` holds; none when there is no file.
pub(crate) fn read_there(abs: &Path) -> std::io::Result<Option<Vec<u8>>> {
    match std::fs::read(abs) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Writes `new` over the project file `rel`, in place, so it keeps its mode,
/// group and links. Refused unless the file holds `old`, none for no file; one
/// that holds `new` already is not written, and one that does not open is left as
/// it is. When the write fails the file gets `old` back, and the error says so or
/// whether history has it (`kept`).
pub(crate) fn write_over(
    p: &Project,
    own: &OwnWrites,
    rel: &str,
    old: Option<&[u8]>,
    new: &[u8],
    kept: bool,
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
        let written = file.set_len(0).and_then(|()| file.write_all(new));
        drop(file);
        if let Err(e) = written {
            own.mark_unknown(&abs);
            let back = resolve_write(p, rel).is_ok_and(|again| again == abs)
                && put_back(&mut own, &abs, old, new).unwrap_or(false);
            let state = match old {
                None if back => "no file was made",
                None => "part of it may be on disk",
                Some(_) if back => "it holds its old text",
                Some(_) if kept => "its text is in history",
                Some(_) => "its old text is gone",
            };
            return Err(format!("write failed, {state}: {rel}: {e}"));
        }
    }
    own.mark_written(&abs, new);
    Ok(())
}

/// Gives the file at `abs` back what it held before a write of `new` failed.
/// False when it holds anything but the start of `new`: that is not ours.
fn put_back(
    own: &mut Changing,
    abs: &Path,
    old: Option<&[u8]>,
    new: &[u8],
) -> std::io::Result<bool> {
    let now = read_there(abs)?;
    let is_back = now.as_deref() == old;
    if !is_back && !now.is_some_and(|now| new.starts_with(&now)) {
        return Ok(false);
    }
    if let Some(old) = old {
        if !is_back {
            std::fs::write(abs, old)?;
        }
        own.mark_written(abs, old);
    } else {
        if !is_back {
            std::fs::remove_file(abs)?;
        }
        own.mark_removed(abs);
    }
    Ok(true)
}

/// Where the project file `rel` goes back to, and the folders it lacks there,
/// the deepest first. Refused while something is at that place, and when its
/// folder leads out of the project or is a file by now.
fn restore_place(p: &Project, rel: &str) -> Result<(PathBuf, Vec<PathBuf>), String> {
    let abs = p.root.join(rel);
    let there = abs
        .ancestors()
        .skip(1)
        .find(|folder| occupied(folder))
        .unwrap_or(&p.root);
    let folder = inside(&p.root, there)?;
    if !folder.is_dir() {
        return Err(format!("not a directory: {}", there.display()));
    }
    let rest = abs.strip_prefix(there).map_err(|e| e.to_string())?;
    let place = folder.join(rest);
    check_free(&place, rel)?;
    let missing = place
        .ancestors()
        .skip(1)
        .take_while(|above| *above != folder)
        .map(Path::to_path_buf)
        .collect();
    Ok((place, missing))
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

/// The project's deleted files that can be restored, the last deleted first.
/// Left out are those whose place is taken, those whose folder leads out of the
/// project or is a file by now, and anything else in the trash.
pub fn list_trash(p: &Project) -> Result<Vec<TrashEntry>, String> {
    let names = match std::fs::read_dir(trash_home(p)) {
        Ok(names) => names,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("trash unreadable: {e}")),
    };
    let mut found: Vec<(u64, TrashEntry)> = names
        .filter_map(|name| {
            let token = name.ok()?.file_name().into_string().ok()?;
            let (rel, stamp) = split_trash_name(&token, cfg!(windows))?;
            restore_place(p, &rel).ok()?;
            let rel = rel.into();
            Some((stamp, TrashEntry { token, rel }))
        })
        .collect();
    found.sort_by(|(a, x), (b, y)| b.cmp(a).then_with(|| x.token.cmp(&y.token)));
    Ok(found.into_iter().map(|(_, entry)| entry).collect())
}

/// Restore the file a [`trash_file`] token names to its original path, which
/// is returned. Refused while something else is there.
pub fn undo_trash(p: &Project, own: &OwnWrites, token: &str) -> Result<String, String> {
    let (rel, _) = split_trash_name(token, cfg!(windows))
        .filter(|_| Path::new(token).file_name().is_some_and(|n| n == token))
        .ok_or_else(|| format!("not a trash token: {token}"))?;
    let src = trash_home(p).join(token);
    if !occupied(&src) {
        return Err(format!("no longer in the trash: {rel}"));
    }
    let mut own = own.changing(p, &[&guard::resolved(&p.root.join(&rel))])?;
    let (dest, missing) = restore_place(p, &rel)?;
    for folder in missing.iter().rev() {
        std::fs::create_dir(folder).map_err(|e| format!("restore failed: {e}"))?;
        own.mark_settled(folder);
    }
    move_file(&src, &dest, "restore")?;
    own.mark_settled(&dest);
    Ok(rel_to(&p.root, &dest)?.into_string())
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

/// Resolve `candidate` for writing: an existing path resolves strictly
/// (symlinks followed, must stay under the root); a missing one is its name in
/// its canonicalized folder, so a write never lands through a symlink that
/// points outside the project. A symlink to nothing is refused: a write would
/// create its target. Parents must exist: writes never create them.
pub fn resolve_write(p: &Project, candidate: &str) -> Result<PathBuf, String> {
    let existing = resolve_in(p, candidate);
    if existing.is_ok() {
        return existing;
    }
    let entry = resolve_entry(p, candidate)?;
    if !occupied(&entry) {
        Ok(entry)
    } else if entry.exists() {
        existing
    } else {
        Err(format!("forbidden path (broken link): {}", candidate))
    }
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
    let kept = replaced.is_some_and(|cur| store.keep(rel.as_str(), cur).is_ok());
    write_over(p, own, rel.as_str(), current.as_deref(), bytes, kept)?;
    if current.is_none() && base.is_none() {
        return Ok(Saved { lost: None });
    }
    let kept = store.keep(rel.as_str(), bytes);
    Ok(Saved {
        lost: kept.err().and_then(RevisionSkipReason::lost),
    })
}

/// Whether `to` is `from` in another letter case, the only entry of the folder
/// with that name: a disk that ignores case then finds `from` at `to`.
fn respells(from: &Path, to: &Path) -> bool {
    let fold = |name: &OsStr| name.to_string_lossy().to_lowercase();
    let only_entry = |dir: &Path, name: &OsStr| -> std::io::Result<bool> {
        let mut found = false;
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?.file_name();
            if fold(&entry) == fold(name) {
                if entry != from.file_name().unwrap_or_default() {
                    return Ok(false);
                }
                found = true;
            }
        }
        Ok(found)
    };
    from == to
        || from.parent() == to.parent()
            && to
                .parent()
                .zip(to.file_name())
                .is_some_and(|(dir, name)| only_entry(dir, name).unwrap_or(false))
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
    if !respells(&from, &to) {
        check_free(&to, new_rel.as_str())?;
    }
    std::fs::rename(&from, &to).map_err(|e| format!("rename failed: {}", e))?;
    own.mark_removed(&from);
    own.mark_settled(&to);
    Ok(())
}

/// Stat of a project file. One that is missing, unreadable or outside the
/// project reads as absent (`None`), as the frontend seam's contract has it.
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_scratch::project;

    #[test]
    fn hidden_names_skip_artifacts() {
        assert!(is_hidden_name(".git"));
        assert!(is_hidden_name("x.aux"));
        assert!(!is_hidden_name("main.tex"));
    }

    #[test]
    fn what_windows_reads_otherwise_in_a_project_path_is_refused_only_there() {
        for (rel, refusal) in [
            ("ch\\main.tex", "project paths use '/' separators"),
            ("link.tex:s", "a file name cannot hold ':' on Windows"),
            ("C:x", "a file name cannot hold ':' on Windows"),
            (
                "ch./a.tex",
                "a file name cannot end with a dot or a space on Windows",
            ),
            (
                "a.tex ",
                "a file name cannot end with a dot or a space on Windows",
            ),
        ] {
            assert_eq!(check_spelling(rel, true), Err(format!("{refusal}: {rel}")));
            assert_eq!(check_spelling(rel, false), Ok(()));
        }
        assert_eq!(check_spelling("./../ch/main.tex", true), Ok(()));
    }

    /// A project path in a call goes through the check: refused with
    /// a `\` on Windows, kept as one name elsewhere, and spelled one way.
    #[test]
    fn a_sent_project_path_is_checked() {
        let parse = |rel: &str| serde_json::from_value::<Rel>(rel.into());
        for (given, kept) in [
            ("./ch//a.tex/", "ch/a.tex"),
            ("ch/./a..b.tex", "ch/a..b.tex"),
            (".", ""),
        ] {
            assert_eq!(parse(given).unwrap().as_str(), kept, "{given}");
        }
        let mut bad = crate::test_scratch::escapes();
        bad.extend(["ch/../a.tex", "ch/..", "//etc/hosts"]);
        for bad in bad {
            assert!(parse(bad).is_err(), "{bad}");
        }
        let parsed = parse("ch\\main.tex");
        if cfg!(windows) {
            let e = parsed.unwrap_err().to_string();
            assert!(e.contains("project paths use '/' separators"), "{e}");
        } else {
            assert_eq!(parsed.unwrap().as_str(), "ch\\main.tex");
        }
    }

    fn path(rel: &str) -> &Utf8UnixPath {
        Utf8UnixPath::new(rel)
    }

    #[test]
    fn resolve_blocks_escape() {
        let (p, _dir) = &project("fs-escape", &[]);
        for bad in crate::test_scratch::escapes() {
            assert!(resolve_in(p, bad).is_err(), "{bad}");
        }
        assert!(resolve_in(p, "").is_err());
        assert!(resolve_in(p, "a\0b").is_err());
    }

    #[test]
    fn a_delete_is_confirmed_by_repeating_the_path() {
        let own = &OwnWrites::default();
        let (p, dir) = &project("fs-confirm", &[]);
        std::fs::write(dir.join("a.tex"), "hi").unwrap();
        for unconfirmed in [None, Some(path("b.tex"))] {
            assert_eq!(
                trash_file(p, own, path("a.tex"), unconfirmed).unwrap_err(),
                "confirm needed: call again with confirm set to a.tex"
            );
        }
        assert!(dir.join("a.tex").exists());
        trash_file(p, own, path("a.tex"), Some(path("a.tex"))).unwrap();
        assert!(!dir.join("a.tex").exists());
    }

    #[test]
    fn trash_round_trip_restores_bytes_of_an_underscored_path() {
        let own = &OwnWrites::default();
        let (p, dir) = &project("fs-roundtrip", &[]);
        let rel = "a__b/my__notes.tex";
        std::fs::create_dir_all(dir.join("a__b")).unwrap();
        std::fs::write(dir.join(rel), "hello").unwrap();
        let token = trash_file(p, own, path(rel), Some(path(rel))).unwrap();
        assert!(!dir.join(rel).exists());
        let up = format!("../{token}");
        for bad in [rel, "", "gone.tex__gone.tex__1", &up] {
            assert!(undo_trash(p, own, bad).is_err(), "{bad}");
        }
        let back = undo_trash(p, own, &token).unwrap();
        assert_eq!(back, rel);
        assert_eq!(std::fs::read_to_string(dir.join(rel)).unwrap(), "hello");
        assert!(undo_trash(p, own, &token).is_err(), "restored once");
        // Another spelling of the path is the same file, which comes back under
        // its own name.
        let mut spelled = vec!["./a__b//my__notes.tex"];
        if cfg!(any(windows, target_os = "macos")) {
            spelled.push("a__b/MY__Notes.TEX");
        }
        for spelled in spelled.into_iter().map(path) {
            let token = trash_file(p, own, spelled, Some(spelled)).unwrap();
            let back = undo_trash(p, own, &token).unwrap();
            assert_eq!(back, rel);
            assert_eq!(std::fs::read_to_string(dir.join(rel)).unwrap(), "hello");
        }
        // A file made there since the delete is not replaced, and the deleted
        // one stays in the trash until its place is free.
        let listed = || -> Vec<String> {
            let entries = list_trash(p).unwrap().into_iter();
            entries.map(|entry| entry.token).collect()
        };
        assert!(listed().is_empty());
        let token = trash_file(p, own, path(rel), Some(path(rel))).unwrap();
        assert_eq!(listed(), [&*token]);
        std::fs::write(dir.join(rel), "newer").unwrap();
        assert!(listed().is_empty(), "its place is taken");
        let err = undo_trash(p, own, &token).unwrap_err();
        assert!(err.contains("already exists"), "{err}");
        assert_eq!(std::fs::read_to_string(dir.join(rel)).unwrap(), "newer");
        std::fs::remove_file(dir.join(rel)).unwrap();
        undo_trash(p, own, &token).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join(rel)).unwrap(), "hello");
        // Deletes of one path in quick succession keep every copy.
        let tokens: Vec<String> = (0..50)
            .map(|n| {
                std::fs::write(dir.join(rel), n.to_string()).unwrap();
                trash_file(p, own, path(rel), Some(path(rel))).unwrap()
            })
            .collect();
        // Strange names in the trash are not listed. The others are, the last
        // delete first by the number in the name, also once the folder is gone.
        let home = trash_home(p);
        for strange in ["notes.txt", ".DS_Store", "a.tex__a.tex__x"] {
            std::fs::write(home.join(strange), "").unwrap();
        }
        std::fs::remove_dir(dir.join("a__b")).unwrap();
        let old = trash_name(rel, 9);
        std::fs::write(home.join(&old), "").unwrap();
        let newest_first = tokens.iter().rev().chain([&old]);
        assert_eq!(listed(), newest_first.cloned().collect::<Vec<_>>());
        // A file where its folder was holds a delete back.
        std::fs::write(dir.join("a__b"), "").unwrap();
        assert!(listed().is_empty());
        assert!(undo_trash(p, own, &old).is_err());
        std::fs::remove_file(dir.join("a__b")).unwrap();
        for (n, token) in tokens.iter().enumerate() {
            undo_trash(p, own, token).unwrap();
            let back = std::fs::read_to_string(dir.join(rel)).unwrap();
            assert_eq!(back, n.to_string());
            std::fs::remove_file(dir.join(rel)).unwrap();
        }
        #[cfg(unix)]
        {
            // A `\` is part of a name here, and that name comes back too.
            for rel in ["a\\b.tex", "a\\", "c\\d/f.tex"] {
                std::fs::create_dir_all(dir.join(rel).parent().unwrap()).unwrap();
                std::fs::write(dir.join(rel), "slash").unwrap();
                let token = trash_file(p, own, path(rel), Some(path(rel))).unwrap();
                undo_trash(p, own, &token).unwrap();
                assert_eq!(std::fs::read_to_string(dir.join(rel)).unwrap(), "slash");
            }
            // A file that cannot leave its folder leaves no copy in the trash.
            use std::os::unix::fs::PermissionsExt;
            let mode = |m| std::fs::set_permissions(dir, PermissionsExt::from_mode(m)).unwrap();
            std::fs::write(dir.join("kept.tex"), "kept").unwrap();
            mode(0o500);
            let refused = trash_file(p, own, path("kept.tex"), Some(path("kept.tex")));
            mode(0o700);
            // Root moves it anyway.
            if refused.is_err() {
                assert!(dir.join("kept.tex").exists());
                let mut left = std::fs::read_dir(&home).unwrap();
                assert!(
                    !left.any(|e| e.unwrap().file_name().to_string_lossy().starts_with("kept"))
                );
            }
        }
    }

    #[test]
    fn a_copied_file_outlives_an_original_that_is_already_gone() {
        let (_, dir) = &project("fs-copy-gone", &[]);
        std::fs::write(dir.join("copy.tex"), "kept").unwrap();
        finish_move(&dir.join("gone.tex"), &dir.join("copy.tex")).unwrap();
        assert_eq!(std::fs::read(dir.join("copy.tex")).unwrap(), b"kept");
    }

    /// A data dir reached through a link (one moved to another disk), and
    /// spelled with a `..` through a dir that does not exist yet, still
    /// takes a delete back. (Unix only: a Windows symlink needs a privilege.)
    #[cfg(unix)]
    #[test]
    fn undo_restores_through_a_linked_data_dir() {
        let real = crate::test_scratch::dir("linked-appdata");
        let link = crate::test_scratch::dir("linked-appdata-link");
        let _ = std::fs::remove_dir_all(&real);
        let _ = std::fs::remove_file(&link);
        std::fs::create_dir_all(&real).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let own = &OwnWrites::default();
        let (p, dir) = project("fs-linked-data", &[]);
        let dirs = Arc::new(Dirs::under(&link.join("missing/../data")));
        let p = &Project { dirs, ..p };
        std::fs::write(dir.join("a.tex"), "hello").unwrap();
        let trashed = trash_file(p, own, path("a.tex"), Some(path("a.tex"))).unwrap();
        assert_eq!(undo_trash(p, own, &trashed).unwrap(), "a.tex");
    }

    #[test]
    fn a_delete_lands_in_the_app_trash_dir() {
        let own = &OwnWrites::default();
        let (p, dir) = &project("fs-apptrash", &[]);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub/a.tex"), "x").unwrap();
        let rel = path("sub/a.tex");
        let token = trash_file(p, own, rel, Some(rel)).unwrap();
        let app_dir = p
            .dirs
            .data()
            .join("maleficium-trash")
            .join(p.id.to_string());
        assert!(app_dir.join(&token).is_file());
        let stamp = token.strip_prefix("a.tex__sub__a.tex__").unwrap();
        assert!(!stamp.is_empty() && stamp.bytes().all(|b| b.is_ascii_digit()));
        // Nothing the app keeps of a project goes into its folder.
        let main = path("main.tex");
        save(p, own, main, b"old", None).unwrap();
        save(p, own, main, b"new", Some(b"old")).unwrap();
        crate::mainfile::set_association(p, main).unwrap();
        let outdir = crate::outputs::outputs_of(p, main).unwrap().outdir;
        for kept in [p.dirs.data(), p.dirs.cache(), &app_dir, &outdir] {
            assert!(!kept.starts_with(dir), "{}", kept.display());
        }
        let left = std::fs::read_dir(dir).unwrap();
        let mut left: Vec<_> = left.map(|e| e.unwrap().file_name()).collect();
        left.sort();
        assert_eq!(left, ["main.tex", "sub"]);
    }

    #[test]
    fn trash_name_round_trips_underscores_and_percent() {
        for rel in [
            "my__notes.tex",
            "a__b/x.tex",
            "_lead/trail_.tex",
            "100%.tex",
            "%5F.tex",
            "sub/a.tex",
        ] {
            let name = trash_name(rel, 1234);
            assert_eq!(
                split_trash_name(&name, true),
                Some((rel.to_string(), 1234)),
                "{name}"
            );
        }
        // Plain names keep the pre-escaping format, so old entries still decode.
        let plain = trash_name("sub/a.tex", 1234);
        assert_eq!(plain, "a.tex__sub__a.tex__1234");
        // The escaped literal below pins the format undo reads.
        assert_eq!(
            split_trash_name("my%5F%5Fnotes.tex__a%5F%5Fb__my%5F%5Fnotes.tex__1234", true),
            Some(("a__b/my__notes.tex".to_string(), 1234))
        );
    }

    #[test]
    fn split_trash_name_rejects_malformed() {
        for bad in [
            "a.tex__a.tex__12x",
            "a.tex__a.tex__",
            "a%41.tex__a%41.tex__1",
            "a%.tex__a%.tex__1",
            "a___b.tex__a___b.tex__1",
            "a.tex__b.tex__1",
            "a.tex__1",
            "b.tex__a____b.tex__1",
            "..__a__..__1",
            "a.tex__..__a.tex__1",
            "a.tex__a.tex__99999999999999999999",
        ] {
            assert!(split_trash_name(bad, false).is_none(), "{bad}");
            assert!(split_trash_name(bad, true).is_none(), "{bad}");
        }
        // A `\\` and a `:` are part of a name, but on Windows lead elsewhere.
        for name in ["..\\a.tex", "C:a.tex"] {
            let token = trash_name(name, 1);
            assert_eq!(split_trash_name(&token, false), Some((name.into(), 1)));
            assert!(split_trash_name(&token, true).is_none(), "{name}");
        }
    }

    #[test]
    fn save_rename_stat_round_trip() {
        let own = &OwnWrites::default();
        let (p, dir) = &project("fs-mutate", &[]);
        std::fs::create_dir(dir.join("sub")).unwrap();
        save(p, own, path("sub/a.tex"), b"hello", None).unwrap();
        assert_eq!(read_bytes(p, path("sub/a.tex")).unwrap(), b"hello");
        let st = stat_path(p, path("sub/a.tex")).unwrap().unwrap();
        assert_eq!((st.size, st.is_dir), (5, false));
        rename_path(p, own, path("sub/a.tex"), path("sub/b.tex")).unwrap();
        assert!(!dir.join("sub/a.tex").exists());
        assert_eq!(read_bytes(p, path("sub/b.tex")).unwrap(), b"hello");
        assert!(stat_path(p, path("sub/a.tex")).unwrap().is_none());
        // A rename never replaces a file; one that changes only letter case
        // is the same file.
        save(p, own, path("sub/c.tex"), b"other", None).unwrap();
        assert!(rename_path(p, own, path("sub/c.tex"), path("sub/b.tex")).is_err());
        assert_eq!(read_bytes(p, path("sub/b.tex")).unwrap(), b"hello");
        rename_path(p, own, path("sub/b.tex"), path("sub/B.tex")).unwrap();
        // Folders come first, then by name whatever the letter case, and what a
        // compile leaves is not listed.
        for folder in ["sub/z", "sub/out"] {
            std::fs::create_dir(dir.join(folder)).unwrap();
        }
        for file in ["sub/a.tex", "sub/c.aux"] {
            save(p, own, path(file), b"", None).unwrap();
        }
        let listed = list_dir(p, path("sub")).unwrap();
        let names: Vec<_> = listed.iter().map(|e| &*e.name).collect();
        assert_eq!(names, ["z", "a.tex", "B.tex", "c.tex"]);
        // Where case tells two files apart, one never replaces the other, in
        // a folder that cannot be listed or entered either.
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::PermissionsExt;
            let sub = dir.join("sub");
            std::fs::write(sub.join("b.tex"), "lower").unwrap();
            for mode in [0o700, 0o300, 0o600] {
                std::fs::set_permissions(&sub, PermissionsExt::from_mode(mode)).unwrap();
                let renamed = rename_path(p, own, path("sub/b.tex"), path("sub/B.tex"));
                let stat = stat_path(p, path("sub/b.tex"));
                std::fs::set_permissions(&sub, PermissionsExt::from_mode(0o700)).unwrap();
                assert!(renamed.is_err(), "{mode:o}");
                assert!(!matches!(stat, Ok(None)), "it is there: {mode:o}");
                assert_eq!(std::fs::read(sub.join("B.tex")).unwrap(), b"hello");
            }
        }
    }

    #[test]
    fn mutating_ops_reject_escapes() {
        let own = &OwnWrites::default();
        let (p, _dir) = &project("fs-mut-escape", &[]);
        for bad in crate::test_scratch::escapes() {
            assert!(resolve_write(p, bad).is_err(), "{bad}");
            assert!(read_bytes(p, path(bad)).is_err(), "{bad}");
            assert!(
                rename_path(p, own, path(bad), path("ok.tex")).is_err(),
                "{bad}"
            );
            assert!(
                rename_path(p, own, path("ok.tex"), path(bad)).is_err(),
                "{bad}"
            );
            assert!(stat_path(p, path(bad)).unwrap().is_none(), "{bad}");
            assert!(save(p, own, path(bad), b"x", None).is_err(), "{bad}");
        }
        // Writes never create parents on their own.
        assert!(save(p, own, path("no/such/parent/a.tex"), b"x", None).is_err());
    }

    #[test]
    fn save_conflict_check_mirrors_the_frontend() {
        let own = &OwnWrites::default();
        let (p, dir) = &project("fs-save-conflict", &[]);
        // A missing file writes fresh, and the write snapshots a revision.
        save(p, own, path("a.tex"), b"mine", Some(b"synced")).unwrap();
        assert_eq!(crate::history::list(p, path("a.tex")).len(), 1);
        // Saving over the text the buffer last synced, or over its own
        // text, succeeds; an unseen outside edit is refused.
        assert!(save(p, own, path("a.tex"), b"mine2", Some(b"mine")).is_ok());
        assert!(save(p, own, path("a.tex"), b"mine2", Some(b"mine2")).is_ok());
        let err = save(p, own, path("a.tex"), b"mine3", Some(b"stale")).unwrap_err();
        assert!(err.contains("changed on disk"), "{err}");
        assert_eq!(read_bytes(p, path("a.tex")).unwrap(), b"mine2");
        // No base only creates: what is there stays, but for the same text.
        let err = save(p, own, path("a.tex"), b"", None).unwrap_err();
        assert_eq!(err, "a.tex already exists");
        assert!(save(p, own, path("a.tex"), b"mine2", None).is_ok());
        assert_eq!(read_bytes(p, path("a.tex")).unwrap(), b"mine2");
        // Of two that create one file at once, one is refused.
        for n in 0..20 {
            let name = format!("race{n}.tex");
            let create = |text: &'static [u8]| save(p, own, path(&name), text, None).is_ok();
            let made = std::thread::scope(|s| {
                let one = s.spawn(|| create(b"one"));
                (create(b"two"), one.join().unwrap())
            });
            assert_ne!(made.0, made.1, "{name}");
            let held: &[u8] = if made.0 { b"two" } else { b"one" };
            assert_eq!(read_bytes(p, path(&name)).unwrap(), held);
        }
        // Over a text history cannot keep, the new one is recorded if it can be.
        let large = "b".repeat(crate::history::SNAPSHOT_MAX_FILE_BYTES as usize + 1);
        for (rel, held, revisions) in [("big.tex", large.as_str(), 1), ("fig.png", "PNG", 0)] {
            std::fs::write(dir.join(rel), held).unwrap();
            save(p, own, path(rel), b"small", Some(held.as_bytes())).unwrap();
            assert_eq!(crate::history::list(p, path(rel)).len(), revisions);
            assert_eq!(std::fs::read(dir.join(rel)).unwrap(), b"small");
        }
        // No base and no file: a new file, which has no revision yet.
        save(p, own, path("new.tex"), b"", None).unwrap();
        assert!(crate::history::list(p, path("new.tex")).is_empty());
        // A file that takes writes but not reads cannot be compared, so it is
        // left alone. (Unix modes; root reads it anyway.)
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let abs = resolve_in(p, "a.tex").unwrap();
            let mode = std::fs::Permissions::from_mode;
            std::fs::set_permissions(&abs, mode(0o200)).unwrap();
            if std::fs::read(&abs).is_err() {
                let err = save(p, own, path("a.tex"), b"blind", Some(b"mine2")).unwrap_err();
                assert!(err.contains("cannot read"), "{err}");
            }
            std::fs::set_permissions(&abs, mode(0o600)).unwrap();
            assert_eq!(std::fs::read(&abs).unwrap(), b"mine2");
            // One that takes no writes keeps its text, which is in history too,
            // and saving that text over it writes nothing.
            std::fs::write(&abs, "outside").unwrap();
            std::fs::set_permissions(&abs, mode(0o440)).unwrap();
            let kept = || crate::history::list(p, path("a.tex")).len();
            let before = kept();
            if std::fs::OpenOptions::new().write(true).open(&abs).is_err() {
                let err = save(p, own, path("a.tex"), b"x", Some(b"outside")).unwrap_err();
                assert!(err.starts_with("write failed, nothing was written: a.tex: "));
                assert_eq!(std::fs::read(&abs).unwrap(), b"outside");
                assert_eq!(kept(), before + 1);
                assert!(save(p, own, path("a.tex"), b"outside", Some(b"outside")).is_ok());
            }
        }
    }

    #[test]
    fn the_first_save_of_a_file_can_be_undone_from_history() {
        let own = &OwnWrites::default();
        let (p, dir) = &project("fs-save-first-revision", &[]);
        std::fs::write(dir.join("a.tex"), "original").unwrap();
        save(p, own, path("a.tex"), b"edited", Some(b"original")).unwrap();
        let revs = crate::history::list(p, path("a.tex"));
        assert_eq!(revs.len(), 2, "{revs:?}");
        let first = crate::history::get(p, path("a.tex"), &revs[1].rev).unwrap();
        assert_eq!(first, b"original");
        crate::history::restore(p, own, path("a.tex"), &first).unwrap();
        assert_eq!(read_bytes(p, path("a.tex")).unwrap(), b"original");
        // The disk matches the latest revision: only the save is added. An
        // outside edit since then is kept first.
        let kept = || crate::history::list(p, path("a.tex"));
        save(p, own, path("a.tex"), b"two", Some(b"original")).unwrap();
        assert_eq!(kept().len(), 4);
        std::fs::write(dir.join("a.tex"), "outside").unwrap();
        save(p, own, path("a.tex"), b"three", Some(b"outside")).unwrap();
        assert_eq!(kept().len(), 6);
        let outside = crate::history::get(p, path("a.tex"), &kept()[1].rev);
        assert_eq!(outside.unwrap(), b"outside");
        // Saving what is on disk over a file with no history keeps it once.
        std::fs::write(dir.join("b.tex"), "x").unwrap();
        for _ in 0..2 {
            save(p, own, path("b.tex"), b"x", None).unwrap();
        }
        assert_eq!(crate::history::list(p, path("b.tex")).len(), 1);
    }

    #[test]
    fn stat_missing_reads_absent_and_root_stats() {
        let (p, _dir) = &project("fs-stat-absent", &[]);
        assert!(stat_path(p, path("missing.tex")).unwrap().is_none());
        for root in ["", "."] {
            let st = stat_path(p, path(root)).unwrap().unwrap();
            assert!(st.is_dir, "{st:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn writes_never_land_through_an_outside_symlink() {
        let own = &OwnWrites::default();
        let (p, dir) = &project("fs-sym-write", &[]);
        let outside = crate::test_scratch::dir("sym-write-outside");
        let _ = std::fs::remove_dir_all(&outside);
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.tex"), "secret").unwrap();
        std::os::unix::fs::symlink(outside.join("secret.tex"), dir.join("link.tex")).unwrap();
        std::os::unix::fs::symlink(&outside, dir.join("linkdir")).unwrap();
        std::os::unix::fs::symlink(outside.join("new.tex"), dir.join("dangling.tex")).unwrap();
        let secret = path("linkdir/secret.tex");
        // A write through the link is refused, and so is everything beneath
        // the linked directory, whether or not the far side exists.
        assert!(save(p, own, path("link.tex"), b"x", None).is_err());
        assert!(list_dir(p, path("linkdir")).is_err());
        assert!(rename_path(p, own, path("linkdir/secret.tex"), path("b.tex")).is_err());
        assert!(trash_file(p, own, secret, Some(secret)).is_err());
        assert!(save(p, own, path("linkdir/a.tex"), b"x", None).is_err());
        assert!(save(p, own, path("linkdir/secret.tex"), b"x", None).is_err());
        // A link to nothing is refused before its target is made.
        assert!(save(p, own, path("dangling.tex"), b"x", None).is_err());
        assert!(!outside.join("new.tex").exists());
        // A delete is not restored through a folder that became a link out.
        for rel in ["sub/secret.tex", "sub/deep/b.tex"] {
            std::fs::create_dir_all(dir.join(rel).parent().unwrap()).unwrap();
            std::fs::write(dir.join(rel), "x").unwrap();
            let token = trash_file(p, own, path(rel), Some(path(rel))).unwrap();
            std::fs::remove_dir_all(dir.join("sub")).unwrap();
            std::os::unix::fs::symlink(&outside, dir.join("sub")).unwrap();
            assert!(undo_trash(p, own, &token).is_err(), "{rel}");
            assert!(list_trash(p).unwrap().is_empty(), "{rel}");
            assert!(!outside.join("deep").exists());
            std::fs::remove_file(dir.join("sub")).unwrap();
            // It is still in the trash, and comes back once the link is gone.
            undo_trash(p, own, &token).unwrap();
            assert!(dir.join(rel).is_file(), "{rel}");
            std::fs::remove_dir_all(dir.join("sub")).unwrap();
        }
        // A link to a file of the project takes writes.
        std::fs::write(dir.join("real.tex"), "old").unwrap();
        std::os::unix::fs::symlink(dir.join("real.tex"), dir.join("inner.tex")).unwrap();
        save(p, own, path("inner.tex"), b"new", Some(b"old")).unwrap();
        assert_eq!(read_bytes(p, path("real.tex")).unwrap(), b"new");
        std::os::unix::fs::symlink("sub", dir.join("innerdir")).unwrap();
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        save(p, own, path("innerdir/n.tex"), b"n", None).unwrap();
        assert_eq!(list_dir(p, path("innerdir")).unwrap().len(), 1);
        // A rename and a delete move the link itself, wherever it leads, and
        // an undo brings the link back.
        for rel in [
            "inner.tex",
            "innerdir",
            "dangling.tex",
            "link.tex",
            "linkdir",
        ] {
            let to = std::fs::read_link(dir.join(rel)).unwrap();
            rename_path(p, own, path(rel), path("moved")).unwrap();
            assert_eq!(std::fs::read_link(dir.join("moved")).unwrap(), to);
            let token = trash_file(p, own, path("moved"), Some(path("moved"))).unwrap();
            assert!(!dir.join("moved").is_symlink(), "{rel}");
            assert_eq!(list_trash(p).unwrap()[0].token, token);
            undo_trash(p, own, &token).unwrap();
            rename_path(p, own, path("moved"), path(rel)).unwrap();
            assert_eq!(std::fs::read_link(dir.join(rel)).unwrap(), to);
        }
        assert_eq!(read_bytes(p, path("real.tex")).unwrap(), b"new");
        // The outside file is untouched throughout.
        assert_eq!(
            std::fs::read_to_string(outside.join("secret.tex")).unwrap(),
            "secret"
        );
        // A stat through the link reads as absent, never as the outside file.
        assert!(stat_path(p, path("link.tex")).unwrap().is_none());
        let _ = std::fs::remove_dir_all(&outside);
    }
}
