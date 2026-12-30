//! The main file of a project, one for every client. Order: the one the author
//! chose → the one that the `%!TEX root` comment of the `.tex` file opened last
//! names → the `\documentclass` scan → the only `.tex` file → none. A missing
//! file is passed over until it is back.
//!
//! The author's choice is kept in `roots.json`, never in the project. The rest
//! is remembered while the project is open. The text of a file is what its index
//! shows, unsaved text too. The main file has its canonical path, the one its
//! compiles are named by: a link's target, in the letter case the disk has.

use crate::{Project, fs, live, roots};
use typed_path::{Utf8UnixPath, Utf8UnixPathBuf};

use mfw_structure::{FileView, patterns};
use serde::Serialize;
use std::path::{Component, Path, PathBuf};
use ts_rs::TS;

/// Where the resolved main file came from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum MainSource {
    Config,
    Magic,
    Scan,
    Single,
    #[default]
    None,
}

/// A project's main file, root-relative, and where it came from.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MainResolution {
    #[ts(as = "Option<String>")]
    pub rel: Option<Utf8UnixPathBuf>,
    pub source: MainSource,
    /// Every file the scan found, when it found several.
    #[ts(as = "Vec<String>")]
    pub candidates: Vec<Utf8UnixPathBuf>,
}

/// What an open project knows of its main file.
#[derive(Default)]
pub(crate) struct MainFile {
    /// None until it is resolved for the first time.
    now: Option<MainResolution>,
    /// The `.tex` file opened last.
    opened: Option<Utf8UnixPathBuf>,
    /// Each file the scan picked, in that order. The first one still there is
    /// picked again, whatever its text says now: a file that comes changes
    /// nothing, nor does typing in the class line.
    scanned: Vec<Utf8UnixPathBuf>,
}

/// Collapse `.` and `..` lexically, without touching the filesystem: a
/// leading `..` past the start clamps instead of escaping.
fn clean(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            c => out.push(c.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}

fn parse_magic_comment(content: &str) -> Option<String> {
    let v = patterns::TEX_ROOT_COMMENT
        .captures(content)?
        .get(1)?
        .as_str()
        .trim();
    let v = v.strip_prefix('"').unwrap_or(v);
    let v = v.strip_prefix('\'').unwrap_or(v);
    let v = v.strip_suffix('"').unwrap_or(v);
    let v = v.strip_suffix('\'').unwrap_or(v);
    let v = v.trim();
    if v.is_empty() {
        None
    } else {
        Some(v.to_string())
    }
}

/// Whether the disk says that no file is at `path`. One that cannot be looked
/// at is not missing.
pub(crate) fn is_missing(path: &Path) -> bool {
    use std::io::ErrorKind::{NotADirectory, NotFound};
    match std::fs::metadata(path) {
        Ok(found) => !found.is_file(),
        Err(e) => matches!(e.kind(), NotFound | NotADirectory),
    }
}

/// The project file at `path`, joined on `root`: its canonical path, else its
/// lexical one. None when it is missing or outside.
fn file_at(root: &Path, path: &Path) -> Option<Utf8UnixPathBuf> {
    let path = clean(&root.join(path));
    if is_missing(&path) {
        return None;
    }
    let own = fs::inside(root, &path).unwrap_or(path);
    fs::rel_to(root, &own).ok()
}

/// The file that the magic comment in `opened` names, while it is there.
fn named_in(root: &Path, l: &live::Live, opened: &Utf8UnixPath) -> Option<Utf8UnixPathBuf> {
    // The index has a file at its own path only.
    let own = file_at(root, Path::new(opened.as_str()));
    let text = l
        .index
        .get(own.as_deref().unwrap_or(opened).as_str())?
        .text?;
    let named = parse_magic_comment(text)?;
    file_at(root, &Path::new(fs::main_dir(opened).as_str()).join(named))
}

/// Persist the explicit association ("Set as Main File") for the project.
pub fn set_association(p: &Project, rel: &Utf8UnixPath) -> Result<(), String> {
    if rel.as_str().trim().is_empty() {
        return Err(String::from("empty main-file association"));
    }
    roots::remember(p, Some(rel))
}

/// `path` after the rename of `old`, that file or a folder it is in, to `new`.
/// None for another file.
pub(crate) fn moved(
    path: &Utf8UnixPath,
    old: &Utf8UnixPath,
    new: &Utf8UnixPath,
) -> Option<Utf8UnixPathBuf> {
    let rest = path.strip_prefix(old).ok()?;
    // Joining nothing would leave a `/` at the end.
    Some(if rest.as_str().is_empty() {
        new.to_owned()
    } else {
        new.join(rest)
    })
}

/// Have what the main file goes by follow a rename in the project.
/// One whose extension changes is no main file any more.
pub fn follow_rename(p: &Project, old: &Utf8UnixPath, new: &Utf8UnixPath) -> Result<(), String> {
    let moved =
        |path: &Utf8UnixPath| moved(path, old, new).filter(|to| to.extension() == path.extension());
    {
        let mut main = crate::lock(&p.main);
        let MainFile {
            opened, scanned, ..
        } = &mut *main;
        for path in opened.iter_mut().chain(scanned) {
            if let Some(to) = moved(path) {
                *path = to;
            }
        }
    }
    match roots::chosen_main(p)?.and_then(|chosen| moved(&chosen)) {
        Some(to) => set_association(p, &to),
        None => Ok(()),
    }
}

/// The user opened `rel`. Only a `.tex` file counts, and not the one that the
/// comment of the last one names: that is the same document.
pub fn opened(p: &Project, rel: &Utf8UnixPath) {
    let mut main = crate::lock(&p.main);
    let is_named = (main.now.as_ref())
        .is_some_and(|now| now.source == MainSource::Magic && now.rel.as_deref() == Some(rel));
    if rel.extension() == Some("tex") && !is_named {
        main.opened = Some(rel.to_owned());
    }
}

/// Resolve the project's main file over its index [as it is](live::held).
/// `tell` gets the first one, and each that changed, before the next can be
/// resolved. While the author's choice cannot be read, the main file stays.
pub fn resolve(p: &Project, tell: impl FnOnce(&MainResolution)) -> MainResolution {
    let mut main = crate::lock(&p.main);
    let chosen = match (roots::chosen_main(p), &main.now) {
        (Err(_), Some(now)) if now.rel.is_some() => return now.clone(),
        (chosen, _) => chosen.unwrap_or_default(),
    };
    let found = live::held(p, |l| main.find(&p.root, l, chosen));
    if main.now.as_ref() != Some(&found) {
        tell(&found);
        main.now = Some(found.clone());
    }
    found
}

/// `tell` gets the main file as it was last resolved, if it was, before the next
/// can be resolved.
pub fn resolved(p: &Project, tell: impl FnOnce(&MainResolution)) {
    crate::lock(&p.main).now.as_ref().map(tell);
}

impl MainFile {
    /// The main file by what is there now.
    fn find(
        &mut self,
        root: &Path,
        l: &live::Live,
        chosen: Option<Utf8UnixPathBuf>,
    ) -> MainResolution {
        let one = |rel, source| MainResolution {
            rel: Some(rel),
            source,
            candidates: Vec::new(),
        };
        if let Some(rel) = chosen.and_then(|c| file_at(root, Path::new(c.as_str()))) {
            return one(rel, MainSource::Config);
        }
        if let Some(rel) = self.opened.as_ref().and_then(|o| named_in(root, l, o)) {
            return one(rel, MainSource::Magic);
        }
        // Unsaved text may be of a file that is gone.
        let is_there = |rel: &str| !is_missing(&root.join(rel));
        let picked = self.scanned.iter().find(|s| is_there(s.as_str())).cloned();
        let is_tex = |f: &FileView| Utf8UnixPath::new(f.rel).extension() == Some("tex");
        let tex: Vec<_> = l.index.iter().filter(is_tex).collect();
        let is_candidate = |f: &&FileView| {
            let has_class = f
                .symbols
                .is_some_and(|s| s.packages.iter().any(|p| p.class));
            has_class || picked.as_ref().is_some_and(|p| p.as_str() == f.rel)
        };
        let there = |f: &FileView| is_there(f.rel).then(|| f.rel.into());
        let mut candidates: Vec<Utf8UnixPathBuf> =
            tex.iter().filter(is_candidate).filter_map(there).collect();
        if let Some(rel) = picked.clone().or_else(|| candidates.first().cloned()) {
            if picked.is_none() {
                self.scanned.push(rel.clone());
            }
            if candidates.len() == 1 {
                candidates.clear();
            }
            return MainResolution {
                candidates,
                ..one(rel, MainSource::Scan)
            };
        }
        if let [only] = &tex[..]
            && let Some(rel) = there(only)
        {
            return one(rel, MainSource::Single);
        }
        MainResolution::default()
    }
}
