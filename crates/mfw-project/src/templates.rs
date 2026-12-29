//! Project templates, embedded in the binary. Instantiating writes one new
//! project folder.

use crate::{Dirs, guard};

use std::path::{Path, PathBuf};

use serde::Serialize;
use ts_rs::TS;

/// A file a new project gets: its path in the project and its bytes.
type File = (&'static str, &'static [u8]);

/// The files of folders under `templates/`, each at its path in its folder.
macro_rules! files {
    ($($dir:literal: $($name:literal),+);+) => {
        &[$($(($name, include_bytes!(concat!("../templates/", $dir, "/", $name)))),+),+]
    };
}

/// A template, as the gallery shows it.
#[derive(Debug, Clone, Copy, Serialize, TS)]
pub struct Template {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    #[serde(skip)]
    files: &'static [File],
}

/// The templates the gallery lists.
pub const TEMPLATES: [Template; 3] = [
    Template {
        id: "journal",
        name: "Journal Paper (IEEEtran)",
        description: "An IEEE-style two-column journal paper with abstract, keywords, sections and an IEEEtran bibliography.",
        files: files!("journal": "main.tex", "references.bib", "maleficium-links.sty"),
    },
    Template {
        id: "book",
        name: "Book",
        description: "A book with front matter, parts and chapters, and back matter; each chapter in its own file.",
        files: files!(
            "book": "main.tex", "chapters/first.tex", "chapters/second.tex";
            "shared": "maleficium-doc.sty"
        ),
    },
    Template {
        id: "resume",
        name: "Resume",
        description: "A polished one-page resume: name header with contact icons, experience, projects, education and skills.",
        files: files!("resume": "main.tex", "maleficium-resume.sty"),
    },
];

/// The first-run tour.
const WELCOME: Template = Template {
    id: "welcome",
    name: "Welcome to Maleficium",
    description: "A short tour of the editor, compiled from this document.",
    files: files!("welcome": "welcome.tex"; "shared": "maleficium-doc.sty"),
};

/// What every template gets.
const FOOTER: &[File] = files!("shared": "maleficium-footer.sty", "maleficium-mark.pdf");

/// The interactive package, which every template gets too: its name and bytes.
pub const INTERACTIVE: (&str, &[u8]) = (
    "maleficium-interactive.sty",
    include_bytes!("../../../embed-runtime/tex/maleficium-interactive.sty"),
);

/// A project made from a template.
#[derive(Debug, Clone, Serialize, TS)]
pub struct Created {
    /// Absolute path of the new project folder.
    pub path: String,
    /// Whether anything was written: the welcome project may have been there.
    #[serde(skip)]
    pub written: bool,
}

/// A new folder's name: one plain path segment, not hidden.
fn valid_folder(name: &str) -> Result<(), String> {
    let bad = name.is_empty()
        || name.len() > 120
        || name.starts_with('.')
        || name.contains(['/', '\\', '\0'])
        || crate::fs::check_spelling(name, cfg!(windows)).is_err();
    (!bad)
        .then_some(())
        .ok_or_else(|| format!("not a usable folder name: {name:?}"))
}

/// The folder `name` in `parent`, an absolute path. One that is there must be
/// empty.
fn new_folder(parent: &str, name: &str) -> Result<PathBuf, String> {
    valid_folder(name)?;
    if !Path::new(parent).is_absolute() {
        return Err(format!("parent folder must be absolute: {parent}"));
    }
    let parent = guard::canonicalize(Path::new(parent))
        .map_err(|e| format!("parent folder unreachable: {e}"))?;
    if !parent.is_dir() {
        return Err(format!("parent is not a folder: {}", parent.display()));
    }
    let dest = parent.join(name);
    if dest.exists() {
        let mut held =
            std::fs::read_dir(&dest).map_err(|e| format!("cannot read {}: {e}", dest.display()))?;
        if held.next().is_some() {
            return Err(format!(
                "{} already exists and is not empty",
                dest.display()
            ));
        }
    }
    Ok(dest)
}

/// Make a project from the template `id`: `parent/name`, or `parent/id` without a `name`. Without a `parent` it is
/// the welcome project, kept in the data dir and written once.
pub fn create(
    dirs: &Dirs,
    id: &str,
    parent: Option<&str>,
    name: Option<&str>,
) -> Result<Created, String> {
    let template = TEMPLATES
        .into_iter()
        .chain([WELCOME])
        .find(|t| t.id == id)
        .ok_or_else(|| format!("no template named {id}"))?;
    let dest = match parent {
        Some(parent) => new_folder(parent, name.unwrap_or(id))?,
        None if id == WELCOME.id => dirs.data().join("maleficium-welcome"),
        None => {
            return Err(format!(
                "{id} needs `parent`: the absolute folder the new project goes in"
            ));
        }
    };
    let written = parent.is_some() || !dest.exists();
    if written {
        for (rel, bytes) in template.files.iter().chain(FOOTER).chain([&INTERACTIVE]) {
            write(&dest.join(rel), bytes).map_err(|e| format!("cannot write {rel}: {e}"))?;
        }
    }
    Ok(Created {
        path: dest.to_string_lossy().into_owned(),
        written,
    })
}

/// Write a file and the folders it is in.
fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    path.parent().map_or(Ok(()), std::fs::create_dir_all)?;
    std::fs::write(path, bytes)
}
