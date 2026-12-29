//! The interactive package, `maleficium-interactive.sty`, in a project: one
//! made from a template holds it, and any other can be given it.

use mfw_project::templates::{self, Created};
use mfw_project::watch::OwnWrites;
use mfw_project::{Dirs, Project, fs};
use typed_path::{Utf8UnixPath, Utf8UnixPathBuf};

const PACKAGE: &str = "maleficium-interactive.sty";
const STY: &[u8] = include_bytes!("../../../embed-runtime/tex/maleficium-interactive.sty");

/// Makes a project from a template ([`templates::create`]), the package
/// beside its main file.
pub fn create_project(
    dirs: &Dirs,
    template: &str,
    parent: Option<&str>,
    name: Option<&str>,
) -> Result<Created, String> {
    templates::create(dirs, template, parent, name, &[(PACKAGE, STY)])
}

/// Where the package of `main_rel` goes, root-relative.
pub fn beside(main_rel: &Utf8UnixPath) -> Utf8UnixPathBuf {
    fs::main_dir(main_rel).join(PACKAGE)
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
    fs::save(p, own, &rel, STY, None)?;
    Ok(rel.into_string())
}
