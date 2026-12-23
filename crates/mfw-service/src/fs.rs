//! Filesystem operations against explicit session roots. Every op resolves
//! its path against a granted root and rejects escapes before touching
//! the fs.

use crate::Core;

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

use maleficium_events::{RecordOutcome, RevisionSkipReason};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use typed_path::{Utf8UnixPath, Utf8UnixPathBuf};

use super::{FileEntry, hash_root, is_hidden_name};

/// Granted roots, keyed by session id. Roots stay readable until the
/// `Core` is dropped.
#[derive(Default)]
pub(crate) struct Sessions(Mutex<HashMap<String, PathBuf>>);

fn validate_root_id(id: &str) -> Result<&str, String> {
    crate::guard::reject_empty_nul(id)?;
    if id.len() > 64 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return Err("forbidden root id (alphanumeric/dash, max 64)".to_string());
    }
    Ok(id)
}

/// Mint a session root: validate the directory, canonicalize it, store it.
pub fn grant_root(cx: &Core, id: &str, root: &str) -> Result<PathBuf, String> {
    validate_root_id(id)?;
    let canon = crate::guard::canonical_root(root)?;
    cx.sessions()
        .0
        .lock()
        .map_err(|_| "roots lock poisoned".to_string())?
        .insert(id.to_string(), canon.clone());
    Ok(canon)
}

/// Register a project root under its own id (djb2 of the canonical path).
/// Returns the canonical root and the id that names it across the seam.
pub fn grant_project(cx: &Core, root: &str) -> Result<(PathBuf, String), String> {
    let canon = crate::guard::canonical_root(root)?;
    let id = hash_root(&canon.to_string_lossy());
    grant_root(cx, &id, &canon.to_string_lossy())?;
    Ok((canon, id))
}

/// Every granted root by its id, in path order.
pub(crate) fn roots(cx: &Core) -> Result<Vec<(String, PathBuf)>, String> {
    let mut roots: Vec<_> = cx
        .sessions()
        .0
        .lock()
        .map_err(|_| "roots lock poisoned".to_string())?
        .iter()
        .map(|(id, root)| (id.clone(), root.clone()))
        .collect();
    roots.sort_by(|a, b| (&a.1, &a.0).cmp(&(&b.1, &b.0)));
    Ok(roots)
}

/// Look up a session root by id.
pub fn session_root(cx: &Core, id: &str) -> Result<PathBuf, String> {
    validate_root_id(id)?;
    cx.sessions()
        .0
        .lock()
        .map_err(|_| "roots lock poisoned".to_string())?
        .get(id)
        .cloned()
        .ok_or_else(|| format!("unknown project root: {}", id))
}

/// Resolve `candidate` inside the session root: rejects NUL, requires the
/// canonicalized path to sit under the granted root.
pub fn resolve_in(cx: &Core, id: &str, candidate: &str) -> Result<PathBuf, String> {
    crate::guard::reject_empty_nul(candidate)?;
    let root = session_root(cx, id)?;
    let joined = if Path::new(candidate).is_absolute() {
        PathBuf::from(candidate)
    } else {
        root.join(candidate)
    };
    let canon = dunce::canonicalize(&joined)
        .map_err(|e| format!("forbidden path (unresolvable): {}: {}", candidate, e))?;
    if !canon.starts_with(&root) {
        return Err(format!("forbidden path (outside project): {}", candidate));
    }
    Ok(canon)
}

/// Resolve `candidate` for reading: an existing file must resolve inside the
/// root; a missing path resolves lexically (no `..` escape past the root).
pub fn resolve_read(cx: &Core, id: &str, candidate: &str) -> Result<PathBuf, String> {
    if let Ok(p) = resolve_in(cx, id, candidate) {
        return Ok(p);
    }
    crate::guard::reject_empty_nul(candidate)?;
    let root = session_root(cx, id)?;
    if candidate.contains('\0') {
        return Err("forbidden path: NUL byte".to_string());
    }
    if Path::new(candidate).is_absolute() {
        return Err(format!("forbidden path (outside project): {}", candidate));
    }
    let mut depth: i32 = 0;
    for comp in Path::new(candidate).components() {
        match comp {
            std::path::Component::ParentDir => depth -= 1,
            std::path::Component::CurDir => {}
            std::path::Component::Normal(_) => depth += 1,
            _ => return Err(format!("forbidden path (outside project): {}", candidate)),
        }
        if depth < 0 {
            return Err(format!("forbidden path (parent escape): {}", candidate));
        }
    }
    Ok(root.join(candidate))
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

/// An OS path as text for the JSON/MCP boundary. Refuses one that is not
/// UTF-8.
pub fn path_text(path: &Path) -> Result<&str, String> {
    path.to_str()
        .ok_or_else(|| format!("{} is not a UTF-8 path", path.display()))
}

/// An OS path as text with `/` separators on every OS, for URLs.
pub fn path_url(path: &Path) -> Result<String, String> {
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
/// `\`, which would read as a separator where project paths use `/`, and a
/// `:`, which names a drive or a hidden stream of the file before it.
pub(crate) fn check_spelling(rel: &str, windows: bool) -> Result<(), String> {
    if windows && rel.contains('\\') {
        return Err(format!("project paths use '/' separators: {rel}"));
    }
    if windows && rel.contains(':') {
        return Err(format!("a file name cannot hold ':' on Windows: {rel}"));
    }
    Ok(())
}

/// A caller's project-relative path, checked by [`check_spelling`] for this
/// OS and without its `.` and empty segments, so one file has one spelling.
pub fn project_path(rel: &str) -> Result<Utf8UnixPathBuf, String> {
    check_spelling(rel, cfg!(windows))?;
    let segments: Vec<&str> = rel.split('/').filter(|s| !matches!(*s, "" | ".")).collect();
    let root = if rel.starts_with('/') { "/" } else { "" };
    Ok(format!("{root}{}", segments.join("/")).into())
}

/// A project-relative path as the operations take it, checked by
/// [`project_path`] as it is parsed.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema, TS)]
#[schemars(inline)]
pub struct Rel(
    #[ts(as = "String")]
    #[schemars(with = "String")]
    Utf8UnixPathBuf,
);

impl<'de> Deserialize<'de> for Rel {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        de::rel(d).map(Rel)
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

/// `deserialize_with` for project-relative inputs: each value passes
/// [`project_path`]. `rel_opt` needs `default` beside it; on a JsonSchema
/// input also `skip_serializing_if = "Option::is_none"`, which keeps the
/// schema free of a `default`.
pub mod de {
    use serde::{Deserialize, Deserializer};
    use typed_path::Utf8UnixPathBuf;

    fn checked<E: serde::de::Error>(s: String) -> Result<Utf8UnixPathBuf, E> {
        super::project_path(&s).map_err(E::custom)
    }

    pub fn rel<'de, D: Deserializer<'de>>(d: D) -> Result<Utf8UnixPathBuf, D::Error> {
        checked(String::deserialize(d)?)
    }

    pub fn rel_opt<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Utf8UnixPathBuf>, D::Error> {
        Option::<String>::deserialize(d)?.map(checked).transpose()
    }
}

/// App-scoped trash home for one root.
fn trash_home(dirs: &crate::Dirs, root: &Path) -> PathBuf {
    dirs.data()
        .join("maleficium-trash")
        .join(hash_root(&root.to_string_lossy()))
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
fn trash_name(original: &Path, rel: &str) -> String {
    let base = original
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".to_string());
    let stamp = crate::eventlog::now_ms();
    let flat_rel: Vec<String> = rel.split('/').map(escape_component).collect();
    format!(
        "{}__{}__{}",
        escape_component(&base),
        flat_rel.join("__"),
        stamp
    )
}

fn split_trash_name(name: &str) -> Option<(String, String)> {
    let parts: Vec<&str> = name.split("__").collect();
    if parts.len() < 3 {
        return None;
    }
    let stamp = parts[parts.len() - 1];
    if stamp.is_empty() || !stamp.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let base = unescape_component(parts[0])?;
    let comps = parts[1..parts.len() - 1]
        .iter()
        .map(|c| unescape_component(c))
        .collect::<Option<Vec<String>>>()?;
    if comps.last() != Some(&base) {
        return None;
    }
    let rel = comps.join("/");
    if !crate::guard::is_bare_filename(&base)
        || comps.iter().any(|c| c.is_empty())
        || rel.contains('\0')
    {
        return None;
    }
    Some((base, rel))
}

/// Move a project file to the app-local trash home. `confirm` repeats `rel`;
/// a call without it is refused, naming the value to pass. Returns the token
/// [`undo_trash`] takes.
pub fn trash_file(
    cx: &Core,
    id: &str,
    rel: &Utf8UnixPath,
    confirm: Option<&Utf8UnixPath>,
) -> Result<String, String> {
    let abs = resolve_in(cx, id, rel.as_str())?;
    if confirm != Some(rel) {
        return Err(format!(
            "confirm needed: call again with confirm set to {rel}"
        ));
    }
    if !abs.is_file() {
        return Err(format!("not a file: {}", rel));
    }
    let root = session_root(cx, id)?;
    let home = trash_home(cx.dirs(), &root);
    std::fs::create_dir_all(&home).map_err(|e| format!("trash home unreachable: {}", e))?;
    let token = trash_name(&abs, rel.as_str());
    move_file(&abs, &home.join(&token), "trash copy")?;
    super::watch::mark_removed(cx, &abs);
    Ok(token)
}

/// Moves `from` to `to`, by copy and delete when a rename cannot (another
/// volume); `what` names the step in an error.
fn move_file(from: &Path, to: &Path, what: &str) -> Result<(), String> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    let fail = |e: std::io::Error| format!("{what} failed: {e}");
    let bytes = std::fs::read(from).map_err(fail)?;
    std::fs::write(to, &bytes).map_err(fail)?;
    std::fs::remove_file(from).map_err(fail)
}

/// Create the missing folders of `rel` under `root`, one at a time, so none
/// is made past a link that leaves the project.
fn create_dirs_inside(root: &Path, rel: &Path) -> Result<(), String> {
    let mut dir = root.to_path_buf();
    for part in rel.components() {
        dir.push(part);
        match dunce::canonicalize(&dir) {
            Ok(canon) if canon.starts_with(root) => {}
            Ok(_) => {
                return Err(format!(
                    "forbidden path (outside project): {}",
                    rel.display()
                ));
            }
            Err(_) => std::fs::create_dir(&dir).map_err(|e| format!("restore failed: {e}"))?,
        }
    }
    Ok(())
}

/// Restore the file a [`trash_file`] token names to its original path, which
/// is returned.
pub fn undo_trash(cx: &Core, id: &str, token: &str) -> Result<String, String> {
    let root = session_root(cx, id)?;
    let (_base, rel) = split_trash_name(token)
        .filter(|_| Path::new(token).file_name().is_some_and(|n| n == token))
        .ok_or_else(|| format!("not a trash token: {token}"))?;
    let src = trash_home(cx.dirs(), &root).join(token);
    if !src.is_file() {
        return Err(format!("no longer in the trash: {rel}"));
    }
    if let Some(parent) = Path::new(&rel).parent() {
        create_dirs_inside(&root, parent)?;
    }
    let dest = resolve_write(cx, id, &rel)?;
    move_file(&src, &dest, "restore")?;
    super::watch::mark_settled(cx, &dest);
    Ok(dest.to_string_lossy().to_string())
}

/// List one directory level, sorted dirs-first. Hidden/build names skipped.
pub fn list_dir(cx: &Core, id: &str, rel: &Utf8UnixPath) -> Result<Vec<FileEntry>, String> {
    let dir = if rel.as_str().is_empty() || rel.as_str() == "." {
        session_root(cx, id)?
    } else {
        resolve_read(cx, id, rel.as_str())?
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
pub fn read_text(cx: &Core, id: &str, rel: &Utf8UnixPath) -> Result<String, String> {
    let abs = resolve_in(cx, id, rel.as_str())?;
    std::fs::read_to_string(&abs).map_err(|e| format!("read failed: {}", e))
}

/// Resolve `candidate` for writing: an existing path resolves strictly
/// (symlinks followed, must stay under the root); a missing path resolves
/// lexically with its canonicalized parent checked, so a write never lands
/// through a symlink that points outside the project. A symlink to nothing is
/// refused: a write would create its target. Parents must exist: writes never
/// create them.
pub fn resolve_write(cx: &Core, id: &str, candidate: &str) -> Result<PathBuf, String> {
    let probe = resolve_read(cx, id, candidate)?;
    let root = session_root(cx, id)?;
    match dunce::canonicalize(&probe) {
        Ok(canon) => {
            if canon.starts_with(&root) {
                Ok(canon)
            } else {
                Err(format!("forbidden path (outside project): {}", candidate))
            }
        }
        Err(_) => {
            let (parent, name) = probe
                .parent()
                .zip(probe.file_name())
                .ok_or_else(|| format!("forbidden path (no parent directory): {}", candidate))?;
            let canon_parent = dunce::canonicalize(parent)
                .map_err(|e| format!("forbidden path (unresolvable): {}: {}", candidate, e))?;
            if !canon_parent.starts_with(&root) {
                return Err(format!("forbidden path (outside project): {}", candidate));
            }
            if canon_parent.join(name).is_symlink() {
                return Err(format!("forbidden path (broken link): {}", candidate));
            }
            Ok(probe)
        }
    }
}

/// Read a project file as bytes (previews go through here; text reads use
/// `read_text`).
pub fn read_bytes(cx: &Core, id: &str, rel: &Utf8UnixPath) -> Result<Vec<u8>, String> {
    let abs = resolve_in(cx, id, rel.as_str())?;
    std::fs::read(&abs).map_err(|e| format!("read failed: {}", e))
}

/// Save a buffer in one call: refuse when the disk holds an outside edit
/// the caller has not seen (`base`: what the buffer last synced), else
/// write and snapshot a history revision (keeping the overwritten content
/// first when history does not hold it yet). A missing file writes fresh, and
/// with no `base` it is a new file, which gets no revision; a disk that
/// already holds the new bytes saves without complaint. A file that is there
/// but cannot be read is left alone. Returns the revision outcome for the
/// caller's event log.
pub fn save(
    cx: &Core,
    id: &str,
    rel: &Utf8UnixPath,
    bytes: &[u8],
    base: Option<&[u8]>,
) -> Result<RecordOutcome, String> {
    let abs = resolve_write(cx, id, rel.as_str())?;
    let current = match std::fs::read(&abs) {
        Ok(bytes) => Some(bytes),
        // A missing file writes fresh, as the frontend's null-disk read does.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("cannot read what the save would replace: {e}")),
    };
    if let (Some(want), Some(cur)) = (base, current.as_deref())
        && cur != want
        && cur != bytes
    {
        return Err("changed on disk: reload or keep your edits first".to_string());
    }
    std::fs::write(&abs, bytes).map_err(|e| format!("write failed: {}", e))?;
    super::watch::mark_written(cx, &abs, bytes);
    if current.is_none() && base.is_none() {
        return Ok(crate::history::skipped(RevisionSkipReason::NewFile));
    }
    Ok(crate::history::record_over(
        cx,
        id,
        rel,
        current.as_deref(),
        bytes,
    ))
}

/// Rename within the project. Both sides stay confined.
pub fn rename_path(
    cx: &Core,
    id: &str,
    old_rel: &Utf8UnixPath,
    new_rel: &Utf8UnixPath,
) -> Result<(), String> {
    let from = resolve_write(cx, id, old_rel.as_str())?;
    let to = resolve_write(cx, id, new_rel.as_str())?;
    std::fs::rename(&from, &to).map_err(|e| format!("rename failed: {}", e))?;
    super::watch::mark_removed(cx, &from);
    super::watch::mark_settled(cx, &to);
    Ok(())
}

/// Create a project directory and its missing parents.
pub fn make_dir(cx: &Core, id: &str, rel: &Utf8UnixPath) -> Result<(), String> {
    let abs = resolve_write(cx, id, rel.as_str())?;
    std::fs::create_dir_all(&abs).map_err(|e| format!("mkdir failed: {}", e))?;
    super::watch::mark_settled(cx, &abs);
    Ok(())
}

/// Stat of a project file. Missing or unreadable reads as absent (`None`),
/// matching the frontend seam's contract; escapes are errors.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FileStat {
    pub size: u64,
    pub is_file: bool,
    pub is_dir: bool,
}

pub fn stat_path(cx: &Core, id: &str, rel: &Utf8UnixPath) -> Result<Option<FileStat>, String> {
    let probe = if rel.as_str().is_empty() || rel.as_str() == "." {
        session_root(cx, id)?
    } else {
        resolve_read(cx, id, rel.as_str())?
    };
    let root = session_root(cx, id)?;
    let canon = match dunce::canonicalize(&probe) {
        Ok(c) => c,
        Err(_) => return Ok(None),
    };
    if !canon.starts_with(&root) {
        return Ok(None);
    }
    match std::fs::metadata(&canon) {
        Ok(m) => Ok(Some(FileStat {
            size: m.len(),
            is_file: m.is_file(),
            is_dir: m.is_dir(),
        })),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("stat failed: {}", e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_backslash_or_a_colon_in_a_project_path_is_refused_only_on_windows() {
        for (rel, refusal) in [
            ("ch\\main.tex", "project paths use '/' separators"),
            ("link.tex:s", "a file name cannot hold ':' on Windows"),
            ("C:x", "a file name cannot hold ':' on Windows"),
        ] {
            assert_eq!(check_spelling(rel, true), Err(format!("{refusal}: {rel}")));
            assert_eq!(check_spelling(rel, false), Ok(()));
        }
        assert_eq!(check_spelling("ch/main.tex", true), Ok(()));
    }

    /// The api params take a project path through the check: refused with
    /// a `\` on Windows, kept as one name elsewhere, and spelled one way.
    #[test]
    fn api_params_check_project_paths() {
        let parse = |rel: &str| {
            let v = serde_json::json!({"rootId": "x", "rel": rel});
            serde_json::from_value::<crate::api::FileReadParams>(v)
        };
        for (given, kept) in [
            ("./ch//a.tex/", "ch/a.tex"),
            ("ch/./a.tex", "ch/a.tex"),
            ("../a.tex", "../a.tex"),
            ("//etc/hosts", "/etc/hosts"),
            (".", ""),
        ] {
            assert_eq!(parse(given).unwrap().rel.as_str(), kept, "{given}");
        }
        let parsed = parse("ch\\main.tex");
        if cfg!(windows) {
            let e = parsed.unwrap_err().to_string();
            assert!(e.contains("project paths use '/' separators"), "{e}");
        } else {
            assert_eq!(parsed.unwrap().rel.as_str(), "ch\\main.tex");
        }
    }

    fn path(rel: &str) -> &Utf8UnixPath {
        Utf8UnixPath::new(rel)
    }

    fn grant_tmp(cx: &Core, name: &str) -> (String, PathBuf) {
        let dir = crate::test_scratch::dir(&format!("fs-{}", name));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let canon = dunce::canonicalize(&dir).unwrap();
        let id = format!("t-{}", name);
        grant_root(cx, &id, &canon.to_string_lossy()).unwrap();
        (id, canon)
    }

    #[test]
    fn grant_project_mints_byte_hash_id() {
        let cx = &Core::default();
        let dir = crate::test_scratch::dir("fs-proj-ü");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (canon, id) = grant_project(cx, &dir.to_string_lossy()).unwrap();
        assert_eq!(id, hash_root(&canon.to_string_lossy()));
        assert_eq!(session_root(cx, &id).unwrap(), canon);
        std::fs::write(canon.join("main.tex"), "x").unwrap();
        assert!(resolve_in(cx, &id, "main.tex").is_ok());
        assert!(resolve_in(cx, &id, "../x").is_err());
        assert!(grant_project(cx, "relative/dir").is_err());
    }

    #[test]
    fn grant_rejects_bad_ids_and_paths() {
        let cx = &Core::default();
        assert!(grant_root(cx, "", "/tmp").is_err());
        assert!(grant_root(cx, "a/b", "/tmp").is_err());
        assert!(grant_root(cx, "ok-1", "relative/path").is_err());
        assert!(grant_root(cx, "ok-2", "/tmp/a\0b").is_err());
    }

    #[test]
    fn resolve_blocks_escape() {
        let cx = &Core::default();
        let (id, _dir) = grant_tmp(cx, "escape");
        for bad in crate::test_scratch::escapes() {
            assert!(resolve_in(cx, &id, bad).is_err(), "{bad}");
            assert!(resolve_read(cx, &id, bad).is_err(), "{bad}");
        }
        assert!(resolve_in(cx, &id, "").is_err());
        assert!(resolve_in(cx, &id, "a\0b").is_err());
    }

    #[test]
    fn a_delete_is_confirmed_by_repeating_the_path() {
        let cx = &Core::default();
        let (id, dir) = grant_tmp(cx, "confirm");
        std::fs::write(dir.join("a.tex"), "hi").unwrap();
        for unconfirmed in [None, Some(path("b.tex"))] {
            assert_eq!(
                trash_file(cx, &id, path("a.tex"), unconfirmed).unwrap_err(),
                "confirm needed: call again with confirm set to a.tex"
            );
        }
        assert!(dir.join("a.tex").exists());
        trash_file(cx, &id, path("a.tex"), Some(path("a.tex"))).unwrap();
        assert!(!dir.join("a.tex").exists());
    }

    #[test]
    fn trash_round_trip_restores_bytes_of_an_underscored_path() {
        let cx = &Core::default();
        let (id, dir) = grant_tmp(cx, "roundtrip");
        let rel = "a__b/my__notes.tex";
        std::fs::create_dir_all(dir.join("a__b")).unwrap();
        std::fs::write(dir.join(rel), "hello").unwrap();
        let token = trash_file(cx, &id, path(rel), Some(path(rel))).unwrap();
        assert!(!dir.join(rel).exists());
        let up = format!("../{token}");
        for bad in [rel, "", "gone.tex__gone.tex__1", &up] {
            assert!(undo_trash(cx, &id, bad).is_err(), "{bad}");
        }
        let back = undo_trash(cx, &id, &token).unwrap();
        assert_eq!(PathBuf::from(back), dir.join(rel));
        assert_eq!(std::fs::read_to_string(dir.join(rel)).unwrap(), "hello");
        assert!(undo_trash(cx, &id, &token).is_err(), "restored once");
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
        let cx = &Core::with_dirs(crate::Dirs::under(&link.join("missing/../data")));
        let (id, dir) = grant_tmp(cx, "linked-data");
        std::fs::write(dir.join("a.tex"), "hello").unwrap();
        let abs = dir.join("a.tex").to_string_lossy().to_string();
        let trashed = trash_file(cx, &id, path("a.tex"), Some(path("a.tex"))).unwrap();
        assert_eq!(undo_trash(cx, &id, &trashed).unwrap(), abs);
    }

    #[test]
    fn a_delete_lands_in_the_app_trash_dir() {
        let cx = &Core::default();
        let (id, dir) = grant_tmp(cx, "apptrash");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub/a.tex"), "x").unwrap();
        let rel = path("sub/a.tex");
        let token = trash_file(cx, &id, rel, Some(rel)).unwrap();
        let app_dir = cx
            .dirs()
            .data()
            .join("maleficium-trash")
            .join(hash_root(&dir.to_string_lossy()));
        assert!(app_dir.join(&token).is_file());
        let stamp = token.strip_prefix("a.tex__sub__a.tex__").unwrap();
        assert!(!stamp.is_empty() && stamp.bytes().all(|b| b.is_ascii_digit()));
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
            let base = rel.rsplit('/').next().unwrap();
            let name = trash_name(Path::new(base), rel);
            let (b, r) = split_trash_name(&name).unwrap();
            assert_eq!((b.as_str(), r.as_str()), (base, rel), "{}", name);
        }
        // Plain names keep the pre-escaping format, so old entries still decode.
        let plain = trash_name(Path::new("a.tex"), "sub/a.tex");
        assert!(plain.starts_with("a.tex__sub__a.tex__"));
        // The escaped literal below pins the wire format core undo reads.
        assert_eq!(
            split_trash_name("my%5F%5Fnotes.tex__a%5F%5Fb__my%5F%5Fnotes.tex__1234"),
            Some((
                "my__notes.tex".to_string(),
                "a__b/my__notes.tex".to_string()
            ))
        );
    }

    #[test]
    fn split_trash_name_rejects_malformed() {
        assert!(split_trash_name("a.tex__a.tex__12x").is_none());
        assert!(split_trash_name("a.tex__a.tex__").is_none());
        assert!(split_trash_name("a%41.tex__a%41.tex__1").is_none());
        assert!(split_trash_name("a%.tex__a%.tex__1").is_none());
        assert!(split_trash_name("a___b.tex__a___b.tex__1").is_none());
        assert!(split_trash_name("a.tex__b.tex__1").is_none());
        assert!(split_trash_name("a.tex__1").is_none());
        assert!(split_trash_name("b.tex__a____b.tex__1").is_none());
    }

    #[test]
    fn save_rename_mkdir_stat_round_trip() {
        let cx = &Core::default();
        let (id, dir) = grant_tmp(cx, "mutate");
        make_dir(cx, &id, path("sub")).unwrap();
        save(cx, &id, path("sub/a.tex"), b"hello", None).unwrap();
        assert_eq!(read_bytes(cx, &id, path("sub/a.tex")).unwrap(), b"hello");
        let st = stat_path(cx, &id, path("sub/a.tex")).unwrap().unwrap();
        assert_eq!((st.size, st.is_file, st.is_dir), (5, true, false));
        rename_path(cx, &id, path("sub/a.tex"), path("sub/b.tex")).unwrap();
        assert!(!dir.join("sub/a.tex").exists());
        assert_eq!(read_bytes(cx, &id, path("sub/b.tex")).unwrap(), b"hello");
        assert!(stat_path(cx, &id, path("sub/a.tex")).unwrap().is_none());
    }

    #[test]
    fn mutating_ops_reject_escapes() {
        let cx = &Core::default();
        let (id, _dir) = grant_tmp(cx, "mut-escape");
        for bad in crate::test_scratch::escapes() {
            assert!(resolve_write(cx, &id, bad).is_err(), "{bad}");
            assert!(read_bytes(cx, &id, path(bad)).is_err(), "{bad}");
            assert!(
                rename_path(cx, &id, path(bad), path("ok.tex")).is_err(),
                "{bad}"
            );
            assert!(
                rename_path(cx, &id, path("ok.tex"), path(bad)).is_err(),
                "{bad}"
            );
            assert!(make_dir(cx, &id, path(bad)).is_err(), "{bad}");
            assert!(stat_path(cx, &id, path(bad)).is_err(), "{bad}");
            assert!(save(cx, &id, path(bad), b"x", None).is_err(), "{bad}");
        }
        // Writes never create parents on their own.
        assert!(save(cx, &id, path("no/such/parent/a.tex"), b"x", None).is_err());
    }

    #[test]
    fn save_conflict_check_mirrors_the_frontend() {
        let cx = &Core::default();
        let (id, _dir) = grant_tmp(cx, "save-conflict");
        // A missing file writes fresh, and the write snapshots a revision.
        let first = save(cx, &id, path("a.tex"), b"mine", Some(b"synced")).unwrap();
        assert!(first.stored, "{first:?}");
        // Saving over the text the buffer last synced, or over its own
        // text, succeeds; an unseen outside edit is refused.
        assert!(save(cx, &id, path("a.tex"), b"mine2", Some(b"mine")).is_ok());
        assert!(save(cx, &id, path("a.tex"), b"mine2", Some(b"mine2")).is_ok());
        let err = save(cx, &id, path("a.tex"), b"mine3", Some(b"stale")).unwrap_err();
        assert!(err.contains("changed on disk"), "{err}");
        assert_eq!(read_bytes(cx, &id, path("a.tex")).unwrap(), b"mine2");
        // No base: overwrite, keeping what it replaced.
        assert!(
            save(cx, &id, path("a.tex"), b"forced", None)
                .unwrap()
                .stored
        );
        // No base and no file: a new file, which has no revision yet.
        let new = save(cx, &id, path("new.tex"), b"", None).unwrap();
        assert_eq!(new.reason, Some(RevisionSkipReason::NewFile));
        assert!(crate::history::list(cx, &id, path("new.tex")).is_empty());
        // A file that takes writes but not reads cannot be compared, so it is
        // left alone. (Unix modes; root reads it anyway.)
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let abs = resolve_in(cx, &id, "a.tex").unwrap();
            let mode = std::fs::Permissions::from_mode;
            std::fs::set_permissions(&abs, mode(0o200)).unwrap();
            if std::fs::read(&abs).is_err() {
                let err = save(cx, &id, path("a.tex"), b"blind", Some(b"forced")).unwrap_err();
                assert!(err.contains("cannot read"), "{err}");
            }
            std::fs::set_permissions(&abs, mode(0o600)).unwrap();
            assert_eq!(std::fs::read(&abs).unwrap(), b"forced");
        }
    }

    #[test]
    fn the_first_save_of_a_file_can_be_undone_from_history() {
        let cx = &Core::default();
        let (id, dir) = grant_tmp(cx, "save-first-revision");
        std::fs::write(dir.join("a.tex"), "original").unwrap();
        save(cx, &id, path("a.tex"), b"edited", Some(b"original")).unwrap();
        let revs = crate::history::list(cx, &id, path("a.tex"));
        assert_eq!(revs.len(), 2, "{revs:?}");
        let rev = &revs[1].rev;
        assert_eq!(
            crate::history::restore(cx, &id, path("a.tex"), rev).unwrap(),
            b"original"
        );
        assert_eq!(read_bytes(cx, &id, path("a.tex")).unwrap(), b"original");
    }

    #[test]
    fn stat_missing_reads_absent_and_root_stats() {
        let cx = &Core::default();
        let (id, _dir) = grant_tmp(cx, "stat-absent");
        assert!(stat_path(cx, &id, path("missing.tex")).unwrap().is_none());
        for root in ["", "."] {
            let st = stat_path(cx, &id, path(root)).unwrap().unwrap();
            assert!((st.is_dir, st.is_file) == (true, false), "{st:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn writes_never_land_through_an_outside_symlink() {
        let cx = &Core::default();
        let (id, dir) = grant_tmp(cx, "sym-write");
        let outside = crate::test_scratch::dir("sym-write-outside");
        let _ = std::fs::remove_dir_all(&outside);
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.tex"), "secret").unwrap();
        std::os::unix::fs::symlink(outside.join("secret.tex"), dir.join("link.tex")).unwrap();
        std::os::unix::fs::symlink(&outside, dir.join("linkdir")).unwrap();
        std::os::unix::fs::symlink(outside.join("new.tex"), dir.join("dangling.tex")).unwrap();
        // Every mutating op refuses the link itself...
        assert!(save(cx, &id, path("link.tex"), b"x", None).is_err());
        assert!(rename_path(cx, &id, path("link.tex"), path("b.tex")).is_err());
        // ...as well as paths beneath the linked directory, whether or not
        // the far side exists.
        assert!(save(cx, &id, path("linkdir/a.tex"), b"x", None).is_err());
        assert!(save(cx, &id, path("linkdir/secret.tex"), b"x", None).is_err());
        assert!(make_dir(cx, &id, path("linkdir/sub")).is_err());
        // A link to nothing is refused before its target is made.
        assert!(save(cx, &id, path("dangling.tex"), b"x", None).is_err());
        assert!(make_dir(cx, &id, path("dangling.tex")).is_err());
        assert!(!outside.join("new.tex").exists());
        // A delete is not restored through a folder that became a link out,
        // reached directly or past a folder that is gone.
        for (rel, gone) in [("sub/secret.tex", "sub"), ("a/../sub/deep/b.tex", "a")] {
            std::fs::create_dir_all(dir.join("a")).unwrap();
            std::fs::create_dir_all(dir.join(rel).parent().unwrap()).unwrap();
            std::fs::write(dir.join(rel), "x").unwrap();
            let token = trash_file(cx, &id, path(rel), Some(path(rel))).unwrap();
            std::fs::remove_dir_all(dir.join("sub")).unwrap();
            let _ = std::fs::remove_dir_all(dir.join(gone));
            std::os::unix::fs::symlink(&outside, dir.join("sub")).unwrap();
            assert!(undo_trash(cx, &id, &token).is_err(), "{rel}");
            assert!(!outside.join("deep").exists());
            std::fs::remove_file(dir.join("sub")).unwrap();
            // It is still in the trash, and comes back once the link is gone.
            undo_trash(cx, &id, &token).unwrap();
            assert!(dir.join(rel).is_file(), "{rel}");
            std::fs::remove_dir_all(dir.join("sub")).unwrap();
        }
        // A link to a file of the project takes writes.
        std::fs::write(dir.join("real.tex"), "old").unwrap();
        std::os::unix::fs::symlink(dir.join("real.tex"), dir.join("inner.tex")).unwrap();
        save(cx, &id, path("inner.tex"), b"new", None).unwrap();
        assert_eq!(read_bytes(cx, &id, path("real.tex")).unwrap(), b"new");
        // The outside file is untouched throughout.
        assert_eq!(
            std::fs::read_to_string(outside.join("secret.tex")).unwrap(),
            "secret"
        );
        // A stat through the link reads as absent, never as the outside file.
        assert!(stat_path(cx, &id, path("link.tex")).unwrap().is_none());
        let _ = std::fs::remove_dir_all(&outside);
    }
}
