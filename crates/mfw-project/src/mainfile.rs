//! Main-file resolution and associations: every adapter resolves the same
//! root document. Order: explicit association → `%!TEX root` magic →
//! `\documentclass` scan (first wins, deterministic) → single-.tex fallback
//! → none. Resolution never throws: unreadable inputs read as "no main
//! file"; only an unknown root is an error.
//!
//! An association is the main file the author chose, kept with the project in
//! `roots.json` and never as an in-project file. One whose file is missing is
//! passed over until the file is back. A main file that is there has
//! its canonical path, the one its compiles are named by: a link's target, in
//! the letter case the disk has.

use crate::Project;
use typed_path::{Utf8UnixPath, Utf8UnixPathBuf};

use mfw_structure::patterns;
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};
use ts_rs::TS;

/// Where the resolved main file came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum MainSource {
    Config,
    Magic,
    Scan,
    Single,
    None,
}

/// The resolved root document: absolute native paths, as the app state
/// holds today. `candidates` carries the tied scan hits when >1.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MainResolution {
    pub main: Option<String>,
    pub source: MainSource,
    pub candidates: Vec<String>,
}

impl MainResolution {
    fn none() -> Self {
        MainResolution {
            main: None,
            source: MainSource::None,
            candidates: Vec::new(),
        }
    }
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

/// The path of the main file named by `path`: canonical when it is there in
/// `root`, else cleaned lexically.
fn own_path(root: &Path, path: &Path) -> String {
    let path = clean(path);
    let own = crate::fs::inside(root, &path).unwrap_or(path);
    own.to_string_lossy().into_owned()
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

fn has_documentclass(content: &str) -> bool {
    patterns::DOCUMENTCLASS.is_match(content)
}

/// The `.tex` files under `root`. Version control, build outputs, the trash
/// staging dir and symlinks are skipped.
fn walk_tex(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_dir() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == ".git" || name == "out" || name == ".maleficium-trash" {
                continue;
            }
            walk_tex(&path, out);
        } else if kind.is_file() && path.extension().is_some_and(|e| e == "tex") {
            out.push(path);
        }
    }
}

/// Persist the explicit association ("Set as Main File") for the project.
pub fn set_association(p: &Project, rel: &Utf8UnixPath) -> Result<(), String> {
    if rel.as_str().trim().is_empty() {
        return Err(String::from("empty main-file association"));
    }
    crate::roots::remember(p, Some(rel))
}

/// Have the main file the author chose follow the rename of `old`, that file or
/// a folder it is in, to `new`. A file whose extension changes is not
/// followed. Whether it did.
pub fn follow_rename(p: &Project, old: &Utf8UnixPath, new: &Utf8UnixPath) -> Result<bool, String> {
    let Some(chosen) = crate::roots::chosen_main(p) else {
        return Ok(false);
    };
    let Ok(rest) = chosen.strip_prefix(old) else {
        return Ok(false);
    };
    let named = if rest.as_str().is_empty() {
        new.to_owned()
    } else {
        new.join(rest)
    };
    if named.extension() != chosen.extension() {
        return Ok(false);
    }
    set_association(p, &named).map(|()| true)
}

/// Resolve the project's main file. `opened_abs` is the absolute
/// path of the currently opened file (may be non-main), for the magic
/// comment step; one outside the root is not read.
pub fn resolve(p: &Project, opened_abs: Option<&str>) -> MainResolution {
    let chosen = crate::roots::chosen_main(p);
    resolve_with(&p.root, chosen.as_ref().map(|m| m.as_str()), opened_abs)
}

/// The main file [`resolve`] finds with no file open, root-relative; `None`
/// when there is none inside the root.
pub fn main_rel(p: &Project) -> Option<Utf8UnixPathBuf> {
    let main = resolve(p, None).main?;
    crate::fs::rel_to(&p.root, Path::new(&main)).ok()
}

/// `given`, else the project's [`main_rel`]; an error when it has none.
pub fn given_or_resolved(
    p: &Project,
    given: Option<Utf8UnixPathBuf>,
) -> Result<Utf8UnixPathBuf, String> {
    match given {
        Some(rel) => Ok(rel),
        None => main_rel(p).ok_or_else(|| format!("no main file resolved for root {}", p.id)),
    }
}

/// Whether the disk says that no file is at `path`. One that cannot be looked
/// at is not missing.
fn is_missing(path: &Path) -> bool {
    use std::io::ErrorKind::{NotADirectory, NotFound};
    match std::fs::metadata(path) {
        Ok(found) => !found.is_file(),
        Err(e) => matches!(e.kind(), NotFound | NotADirectory),
    }
}

fn resolve_with(root: &Path, assoc_rel: Option<&str>, opened_abs: Option<&str>) -> MainResolution {
    // 1) explicit association, while its file is there
    if let Some(rel) = assoc_rel.filter(|r| !r.trim().is_empty())
        && let chosen = clean(&root.join(rel))
        && !is_missing(&chosen)
    {
        return MainResolution {
            main: Some(own_path(root, &chosen)),
            source: MainSource::Config,
            candidates: Vec::new(),
        };
    }

    // 2) magic comment in the opened file, while the file it names is there
    if let Some(opened) = opened_abs
        && let Ok(own) = crate::fs::inside(root, Path::new(opened))
        && let Ok(content) = std::fs::read_to_string(own)
        && let Some(magic) = parse_magic_comment(&content)
        && let base = Path::new(opened)
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(root)
        && let named = clean(&base.join(magic))
        && !is_missing(&named)
    {
        return MainResolution {
            main: Some(own_path(root, &named)),
            source: MainSource::Magic,
            candidates: Vec::new(),
        };
    }

    // 3) scan for \documentclass (deterministic: sorted, first wins)
    let mut tex_files: Vec<PathBuf> = Vec::new();
    walk_tex(root, &mut tex_files);
    tex_files.sort();
    let mut with_class: Vec<String> = Vec::new();
    for f in &tex_files {
        if std::fs::read_to_string(f)
            .map(|c| has_documentclass(&c))
            .unwrap_or(false)
        {
            with_class.push(f.to_string_lossy().to_string());
        }
    }
    if let Some(first) = with_class.first() {
        return MainResolution {
            main: Some(first.clone()),
            source: MainSource::Scan,
            candidates: if with_class.len() > 1 {
                with_class
            } else {
                Vec::new()
            },
        };
    }

    // 4) single-.tex fallback
    if tex_files.len() == 1 {
        return MainResolution {
            main: Some(tex_files[0].to_string_lossy().to_string()),
            source: MainSource::Single,
            candidates: Vec::new(),
        };
    }
    MainResolution::none()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_scratch;

    fn fixture(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let dir = test_scratch::dir(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (rel, content) in files {
            let path = dir.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, content).unwrap();
        }
        dunce::canonicalize(&dir).unwrap()
    }

    const MAIN: &str = "\\documentclass{article}\n\\begin{document}hi\\end{document}\n";

    #[test]
    fn magic_parses_with_spacing_and_quotes() {
        assert_eq!(
            parse_magic_comment("%!TEX root = main.tex\n\\input{body}"),
            Some(String::from("main.tex"))
        );
        assert_eq!(
            parse_magic_comment("% ! TEX root=  \"ch/main.tex\" "),
            Some(String::from("ch/main.tex"))
        );
        assert_eq!(parse_magic_comment("\\documentclass{article}"), None);
    }

    #[test]
    fn documentclass_needs_the_command() {
        assert!(has_documentclass("\\documentclass[11pt]{article}"));
        assert!(!has_documentclass("\\section{Hi}"));
    }

    #[test]
    fn config_wins() {
        let root = fixture(
            "mainfile-config",
            &[("main.tex", MAIN), ("ch1.tex", "\\section{One}\n")],
        );
        let r = resolve_with(
            &root,
            Some("main.tex"),
            Some(&root.join("ch1.tex").to_string_lossy()),
        );
        assert_eq!(r.source, MainSource::Config);
        assert_eq!(
            r.main,
            Some(root.join("main.tex").to_string_lossy().to_string())
        );
    }

    #[test]
    fn magic_wins_over_scan_and_canonicalizes_dotdot() {
        let root = fixture(
            "mainfile-magic",
            &[
                ("main.tex", MAIN),
                ("sub/ch.tex", "%!TEX root = ../main.tex\n\\section{Two}\n"),
            ],
        );
        let r = resolve_with(
            &root,
            None,
            Some(&root.join("sub/ch.tex").to_string_lossy()),
        );
        assert_eq!(r.source, MainSource::Magic);
        assert_eq!(
            r.main,
            Some(root.join("main.tex").to_string_lossy().to_string())
        );
        // A file outside the project is not read for one.
        let outside = fixture(
            "mainfile-magic-outside",
            &[("notes.txt", "%!TEX root = private.tex\n")],
        );
        let r = resolve_with(
            &root,
            None,
            Some(&outside.join("notes.txt").to_string_lossy()),
        );
        assert_eq!(r.source, MainSource::Scan);
        // One that names a file that is gone names none.
        std::fs::remove_file(root.join("main.tex")).unwrap();
        let ch = root
            .join("sub")
            .join("ch.tex")
            .to_string_lossy()
            .to_string();
        let r = resolve_with(&root, None, Some(&ch));
        assert_eq!((r.source, r.main), (MainSource::Single, Some(ch)));
    }

    #[test]
    fn scan_finds_documentclass_deterministically() {
        let root = fixture(
            "mainfile-scan",
            &[
                ("main.tex", MAIN),
                ("ch1.tex", "\\section{One}\n"),
                ("z.tex", "\\documentclass{book}\n"),
            ],
        );
        let r = resolve_with(&root, None, Some(&root.join("ch1.tex").to_string_lossy()));
        assert_eq!(r.source, MainSource::Scan);
        assert_eq!(
            r.main,
            Some(root.join("main.tex").to_string_lossy().to_string())
        );
        assert_eq!(
            r.candidates,
            vec![
                root.join("main.tex").to_string_lossy().to_string(),
                root.join("z.tex").to_string_lossy().to_string(),
            ]
        );
    }

    #[test]
    fn single_tex_falls_back() {
        let root = fixture("mainfile-single", &[("only.tex", "\\section{only}\n")]);
        let r = resolve_with(&root, None, None);
        assert_eq!(r.source, MainSource::Single);
        assert_eq!(
            r.main,
            Some(root.join("only.tex").to_string_lossy().to_string())
        );
    }

    #[test]
    fn empty_root_resolves_to_none_without_throwing() {
        let root = fixture("mainfile-empty", &[]);
        let r = resolve_with(&root, None, None);
        assert_eq!(r.source, MainSource::None);
        assert!(r.main.is_none());
    }

    #[test]
    fn unlistable_root_resolves_to_none() {
        let r = resolve_with(
            Path::new("/nonexistent/maleficium-mainfile-probe"),
            None,
            None,
        );
        assert_eq!(r.source, MainSource::None);
    }

    #[test]
    fn a_root_names_its_main_file_by_its_project_path() {
        let (p, root) = &test_scratch::project("mainfile-rel", &[("paper/main.tex", MAIN)]);
        assert_eq!(given_or_resolved(p, None).unwrap(), "paper/main.tex");
        let given = Some(Utf8UnixPathBuf::from("other.tex"));
        assert_eq!(given_or_resolved(p, given).unwrap(), "other.tex");
        std::fs::remove_file(root.join("paper/main.tex")).unwrap();
        // Links are not followed, neither out of the project nor in circles.
        #[cfg(unix)]
        {
            let outside = fixture("mainfile-rel-outside", &[("main.tex", MAIN)]);
            for (target, link) in [
                (outside.as_path(), "out-link"),
                (Path::new("."), "a"),
                (Path::new("."), "b"),
            ] {
                std::os::unix::fs::symlink(target, root.join(link)).unwrap();
            }
        }
        assert_eq!(main_rel(p), None);
        assert!(given_or_resolved(p, None).is_err());
        // The one the author set wins while it is there, and an empty one is
        // not taken.
        assert!(set_association(p, Utf8UnixPath::new("  ")).is_err());
        set_association(p, Utf8UnixPath::new("ch/set.tex")).unwrap();
        assert_eq!(main_rel(p), None);
        let set = root.join("ch/set.tex");
        std::fs::create_dir(root.join("ch")).unwrap();
        std::fs::write(&set, "").unwrap();
        std::fs::write(root.join("a.tex"), MAIN).unwrap();
        assert_eq!(main_rel(p).unwrap(), "ch/set.tex");
        // One in a folder that cannot be entered is not missing.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let lock = |mode| {
                let mode = PermissionsExt::from_mode(mode);
                std::fs::set_permissions(root.join("ch"), mode).unwrap();
            };
            lock(0o000);
            let locked = main_rel(p);
            lock(0o755);
            assert_eq!(locked.unwrap(), "ch/set.tex");
        }
        // Deleted, the scan finds another, until it is back.
        std::fs::remove_file(&set).unwrap();
        assert_eq!(main_rel(p).unwrap(), "a.tex");
        std::fs::write(&set, "").unwrap();
        assert_eq!(main_rel(p).unwrap(), "ch/set.tex");
        // It follows a rename of its folder, and none that makes it another
        // kind of file.
        let rel = Utf8UnixPath::new;
        assert!(!follow_rename(p, rel("ch/set.tex"), rel("ch/set.bak")).unwrap());
        std::fs::rename(root.join("ch"), root.join("body")).unwrap();
        assert!(follow_rename(p, rel("ch"), rel("body")).unwrap());
        assert_eq!(main_rel(p).unwrap(), "body/set.tex");
        // One that is a link is the file it leads to.
        #[cfg(unix)]
        {
            std::fs::write(root.join("paper/real.tex"), MAIN).unwrap();
            std::os::unix::fs::symlink("paper/real.tex", root.join("link.tex")).unwrap();
            set_association(p, Utf8UnixPath::new("link.tex")).unwrap();
            assert_eq!(main_rel(p).unwrap(), "paper/real.tex");
        }
    }
}
