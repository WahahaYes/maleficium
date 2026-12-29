//! The interactive package, `maleficium-interactive.sty`, in a project: one
//! made from a template holds it, and any other can be given it.

use mfw_project::templates::INTERACTIVE;
use mfw_project::watch::OwnWrites;
use mfw_project::{Project, fs};
use typed_path::{Utf8UnixPath, Utf8UnixPathBuf};

/// Where the package of `main_rel` goes, root-relative.
pub fn beside(main_rel: &Utf8UnixPath) -> Utf8UnixPathBuf {
    fs::main_dir(main_rel).join(INTERACTIVE.0)
}

/// Writes the package beside `main_rel` and returns its root-relative path;
/// `own` remembers the write for the project's watcher. Refused when a file of
/// that name is already there: the project's own copy is never replaced. When
/// the write fails the file is removed again, or the error says that part of it
/// may be there.
pub fn add(p: &Project, own: &OwnWrites, main_rel: &Utf8UnixPath) -> Result<String, String> {
    let rel = beside(main_rel);
    if fs::resolve_write(p, rel.as_str())?.exists() {
        return Err(format!("{rel} already exists; it is left as it is"));
    }
    fs::save(p, own, &rel, INTERACTIVE.1, None)?;
    Ok(rel.into_string())
}
