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
    /// How many times it changed since the project was opened: of two, the
    /// higher is the newer.
    pub rev: u64,
}

/// What an open project knows of its main file.
#[derive(Default)]
pub(crate) struct MainFile {
    now: MainResolution,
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
fn is_missing(path: &Path) -> bool {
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
/// None for another file, and for one whose extension changes.
fn moved(path: &Utf8UnixPath, old: &Utf8UnixPath, new: &Utf8UnixPath) -> Option<Utf8UnixPathBuf> {
    let rest = path.strip_prefix(old).ok()?;
    let to = if rest.as_str().is_empty() {
        new.to_owned()
    } else {
        new.join(rest)
    };
    (to.extension() == path.extension()).then_some(to)
}

/// Have what the main file goes by follow a rename in the project.
pub fn follow_rename(p: &Project, old: &Utf8UnixPath, new: &Utf8UnixPath) -> Result<(), String> {
    {
        let mut main = crate::lock(&p.main);
        let MainFile {
            opened, scanned, ..
        } = &mut *main;
        for path in opened.iter_mut().chain(scanned) {
            if let Some(to) = moved(path, old, new) {
                *path = to;
            }
        }
    }
    match roots::chosen_main(p)?.and_then(|chosen| moved(&chosen, old, new)) {
        Some(to) => set_association(p, &to),
        None => Ok(()),
    }
}

/// The user opened `rel`. Only a `.tex` file counts, and not the one that the
/// comment of the last one names: that is the same document.
pub fn opened(p: &Project, rel: &Utf8UnixPath) {
    let mut main = crate::lock(&p.main);
    let is_named = main.now.source == MainSource::Magic && main.now.rel.as_deref() == Some(rel);
    if rel.extension() == Some("tex") && !is_named {
        main.opened = Some(rel.to_owned());
    }
}

/// Resolve the project's main file over its index [as it is](live::held).
/// `tell` gets one that changed before the next can be resolved. While the
/// author's choice cannot be read, the main file stays.
pub fn resolve(p: &Project, tell: impl FnOnce(&MainResolution)) -> MainResolution {
    let mut main = crate::lock(&p.main);
    let chosen = match roots::chosen_main(p) {
        Err(_) if main.now.rel.is_some() => return main.now.clone(),
        chosen => chosen.unwrap_or_default(),
    };
    let mut found = live::held(p, |l| main.find(&p.root, l, chosen));
    if found != main.now {
        found.rev += 1;
        main.now = found;
        tell(&main.now);
    }
    main.now.clone()
}

impl MainFile {
    /// The main file by what is there now, under the `rev` of the last one.
    fn find(
        &mut self,
        root: &Path,
        l: &live::Live,
        chosen: Option<Utf8UnixPathBuf>,
    ) -> MainResolution {
        let rev = self.now.rev;
        let one = |rel, source| MainResolution {
            rel: Some(rel),
            source,
            candidates: Vec::new(),
            rev,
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
        MainResolution {
            rev,
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::MainSource::{Config, Magic, Scan, Single};
    use super::*;
    use crate::Dirs;
    use crate::test_scratch::{self, project};
    use crate::unsaved;

    const MAIN: &str = "\\documentclass{article}\n\\begin{document}hi\\end{document}\n";

    /// The main file of `p` as the disk is now.
    fn now(p: &Project) -> MainResolution {
        live::with(p, |_| ());
        resolve(p, |_| ())
    }

    /// [`now`], as its source and its path, empty without one.
    fn main_of(p: &Project) -> (MainSource, String) {
        let main = now(p);
        (main.source, main.rel.unwrap_or_default().into_string())
    }

    fn found(source: MainSource, rel: &str) -> (MainSource, String) {
        (source, rel.to_owned())
    }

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

    /// What decides, in order, and what each falls back on.
    #[test]
    fn a_choice_wins_over_a_comment_and_a_comment_over_the_scan() {
        let rel = Utf8UnixPath::new;
        let (_, root) = &project(
            "mainfile-order",
            &[
                ("main.tex", MAIN),
                ("sub/ch.tex", "%!TEX root = ../thesis.tex\n\\section{Two}\n"),
                ("sub/out.tex", "%!TEX root = ../../private.tex\n"),
                ("sub/note.tex", "% \\documentclass{article}\n"),
                ("thesis.tex", "\\input{preamble}\n"),
                ("z.tex", "\\documentclass{book}\n"),
            ],
        );
        // Other tests need the roots.json that this one takes away.
        let dirs = Dirs::under(&test_scratch::dir("mainfile-order-dirs"));
        let p = &Project::at(root.clone(), &dirs, &Default::default());
        let scanned = MainResolution {
            rel: Some("main.tex".into()),
            source: Scan,
            candidates: vec!["main.tex".into(), "z.tex".into()],
            rev: 1,
        };
        assert_eq!(now(p), scanned);
        let mut told = Vec::new();
        resolve(p, |main| told.push(main.clone()));
        assert_eq!(told, [], "nothing changed");
        opened(p, rel("sub/ch.tex"));
        resolve(p, |main| told.push(main.clone()));
        assert_eq!((told[0].source, told[0].rev), (Magic, 2));
        assert_eq!(told[0].rel.as_deref(), Some(rel("thesis.tex")));

        // A figure and the main file itself leave it as it is.
        for other in ["fig.png", "thesis.tex"] {
            opened(p, rel(other));
            assert_eq!(main_of(p), found(Magic, "thesis.tex"), "{other}");
        }
        // A comment that names a file that is gone, or outside, names none.
        std::fs::remove_file(root.join("thesis.tex")).unwrap();
        assert_eq!(main_of(p), found(Scan, "main.tex"));
        std::fs::write(root.join("thesis.tex"), "").unwrap();
        assert_eq!(main_of(p), found(Magic, "thesis.tex"));
        // The comment counts as typed.
        let typed = Some("%!TEX root = ../z.tex".to_owned());
        unsaved::lay(p, 0, rel("sub/ch.tex"), typed).unwrap();
        assert_eq!(main_of(p), found(Magic, "z.tex"));
        unsaved::lay(p, 0, rel("sub/ch.tex"), None).unwrap();
        opened(p, rel("sub/out.tex"));
        assert_eq!(main_of(p), found(Scan, "main.tex"));

        // What the author chose wins while it is there, and an empty choice is
        // not taken.
        assert!(set_association(p, rel("  ")).is_err());
        set_association(p, rel("ch/set.tex")).unwrap();
        assert_eq!(main_of(p), found(Scan, "main.tex"));
        let set = root.join("ch/set.tex");
        std::fs::create_dir(root.join("ch")).unwrap();
        std::fs::write(&set, "").unwrap();
        assert_eq!(main_of(p), found(Config, "ch/set.tex"));
        opened(p, rel("sub/ch.tex"));
        assert_eq!(main_of(p), found(Config, "ch/set.tex"));
        // One in a folder that cannot be entered is not missing.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let lock = |mode| {
                let mode = PermissionsExt::from_mode(mode);
                std::fs::set_permissions(root.join("ch"), mode).unwrap();
            };
            lock(0o000);
            let locked = main_of(p);
            lock(0o755);
            assert_eq!(locked, found(Config, "ch/set.tex"));
        }
        // It stays while what was chosen cannot be read.
        let (roots, kept) = (p.dirs.data().join("roots.json"), root.join("kept"));
        std::fs::rename(&roots, &kept).unwrap();
        std::fs::create_dir(&roots).unwrap();
        assert_eq!(main_of(p), found(Config, "ch/set.tex"));
        std::fs::remove_dir(&roots).unwrap();
        std::fs::rename(&kept, &roots).unwrap();
        std::fs::remove_file(&set).unwrap();
        assert_eq!(main_of(p), found(Magic, "thesis.tex"));
        std::fs::write(&set, "").unwrap();
        assert_eq!(main_of(p), found(Config, "ch/set.tex"));
        // One that is a link is the file it leads to.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("sub/note.tex", root.join("link.tex")).unwrap();
            set_association(p, rel("link.tex")).unwrap();
            assert_eq!(main_of(p), found(Config, "sub/note.tex"));
        }
    }

    /// The scan keeps to the file it picked first: a file that comes does not
    /// change it, and one that comes back is picked again.
    #[test]
    fn the_scan_keeps_the_file_it_picked() {
        let (p, root) = &project("mainfile-scan", &[]);
        assert_eq!(now(p), MainResolution::default());
        let write = |rel: &str, text: &str| std::fs::write(root.join(rel), text).unwrap();
        write("only.tex", "\\section{only}\n");
        assert_eq!(main_of(p), found(Single, "only.tex"));
        write("m.tex", MAIN);
        assert_eq!(main_of(p), found(Scan, "m.tex"));
        // One candidate, then two: a class line being typed changes nothing.
        let typed_over = || {
            let before = now(p);
            let typo = MAIN.replace("class", "clas");
            unsaved::lay(p, 0, Utf8UnixPath::new("m.tex"), Some(typo.clone())).unwrap();
            assert_eq!(now(p), before, "unsaved");
            unsaved::lay(p, 0, Utf8UnixPath::new("m.tex"), None).unwrap();
            write("m.tex", &typo);
            assert_eq!(now(p), before, "saved");
            write("m.tex", MAIN);
        };
        typed_over();
        write("a.tex", MAIN);
        assert_eq!(main_of(p), found(Scan, "m.tex"), "a file that came");
        typed_over();
        std::fs::remove_file(root.join("m.tex")).unwrap();
        assert_eq!(main_of(p), found(Scan, "a.tex"));
        write("0.tex", MAIN);
        assert_eq!(main_of(p), found(Scan, "a.tex"));
        write("m.tex", MAIN);
        assert_eq!(main_of(p), found(Scan, "m.tex"), "it is back");
        // Links are not followed, neither out of the project nor in circles.
        #[cfg(unix)]
        {
            let (_, outside) = project("mainfile-scan-outside", &[("main.tex", MAIN)]);
            for rel in ["0.tex", "a.tex", "m.tex", "only.tex"] {
                std::fs::remove_file(root.join(rel)).unwrap();
            }
            for (target, link) in [(outside.as_path(), "out-link"), (Path::new("."), "a")] {
                std::os::unix::fs::symlink(target, root.join(link)).unwrap();
            }
            assert_eq!(now(p).rel, None);
        }
    }

    /// The choice, the file opened last and the scan's pick follow a rename, of
    /// their folder too, but not one that makes them another kind of file.
    #[test]
    fn the_main_file_follows_a_rename() {
        let rel = Utf8UnixPath::new;
        let files = [
            ("0.tex", MAIN),
            ("ch/a.tex", "%!TEX root = b.tex"),
            ("ch/b.tex", ""),
        ];
        let (p, root) = &project("mainfile-rename", &files);
        let rename = |from: &str, to: &str| {
            std::fs::rename(root.join(from), root.join(to)).unwrap();
            follow_rename(p, rel(from), rel(to)).unwrap();
        };
        assert_eq!(main_of(p), found(Scan, "0.tex"));
        rename("0.tex", "z.tex");
        std::fs::write(root.join("1.tex"), MAIN).unwrap();
        assert_eq!(main_of(p), found(Scan, "z.tex"));
        opened(p, rel("ch/a.tex"));
        rename("ch", "body");
        assert_eq!(main_of(p), found(Magic, "body/b.tex"));
        set_association(p, rel("body/b.tex")).unwrap();
        rename("body", "ch");
        assert_eq!(main_of(p), found(Config, "ch/b.tex"));
        rename("ch/b.tex", "ch/b.bak");
        assert_eq!(main_of(p), found(Scan, "z.tex"));
    }

    #[test]
    fn a_root_that_cannot_be_listed_has_no_main_file() {
        let p = test_scratch::project("mainfile-gone", &[]).0;
        std::fs::remove_dir_all(p.root()).unwrap();
        assert_eq!(now(&p).source, MainSource::None);
    }
}
