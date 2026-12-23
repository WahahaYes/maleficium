//! Project templates: the bundled set embedded in the binary.
//! Instantiating writes one new project folder.

use crate::Core;
use typed_path::{Utf8UnixPath, Utf8UnixPathBuf};

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

include!(concat!(env!("OUT_DIR"), "/templates.rs"));

const MANIFEST: &str = "template.json";
/// The interactive-widget package every template carries (see build.rs).
pub const INTERACTIVE_PACKAGE: &str = "maleficium-interactive.sty";
/// The first-run tour: bundled, instantiable, never listed.
pub const WELCOME: &str = "welcome";

/// A template as the gallery shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct TemplateInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    pub category: String,
    /// Root-relative main file.
    #[schemars(with = "String")]
    #[ts(as = "String")]
    pub main: Utf8UnixPathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, schemars::JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct TemplateList {
    pub templates: Vec<TemplateInfo>,
}

/// A project made from a template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, schemars::JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct Created {
    /// Absolute path of the new project folder.
    pub root: String,
    /// Root-relative main file.
    #[schemars(with = "String")]
    #[ts(as = "String")]
    pub main: Utf8UnixPathBuf,
}

/// Where the welcome project is kept, under a data dir.
fn welcome_dir(base: &Path) -> PathBuf {
    base.join("maleficium-welcome")
}

/// A template's files as loaded: (relative path, bytes).
type Files = Vec<(String, Vec<u8>)>;

fn bundled(id: &str) -> Option<TemplateFiles> {
    TEMPLATES.iter().find(|(i, _)| *i == id).map(|(_, f)| *f)
}

fn manifest(bytes: &[u8]) -> Result<TemplateInfo, String> {
    serde_json::from_slice(bytes).map_err(|e| format!("bad {MANIFEST}: {e}"))
}

/// Every bundled template but the welcome project.
pub fn list() -> TemplateList {
    TemplateList {
        templates: TEMPLATES
            .iter()
            .filter(|(id, _)| *id != WELCOME)
            .filter_map(|(_, files)| files.iter().find(|(r, _)| *r == MANIFEST))
            .filter_map(|(_, b)| manifest(b).ok())
            .collect(),
    }
}

/// A bundled template's manifest and files (manifest excluded).
fn load(id: &str) -> Result<(TemplateInfo, Files), String> {
    valid_id(id)?;
    let files = bundled(id).ok_or_else(|| format!("no template named {id}"))?;
    let (_, m) = files
        .iter()
        .find(|(r, _)| *r == MANIFEST)
        .ok_or_else(|| format!("template {id} has no {MANIFEST}"))?;
    let info = manifest(m)?;
    let body = files
        .iter()
        .filter(|(r, _)| *r != MANIFEST)
        .map(|(r, b)| (r.to_string(), b.to_vec()))
        .collect();
    Ok((info, body))
}

fn valid_id(id: &str) -> Result<(), String> {
    let ok = !id.is_empty()
        && id.len() <= 48
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    ok.then_some(())
        .ok_or_else(|| format!("template id must be lowercase letters, digits and dashes: {id}"))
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

/// Write `files` into `dest`, which must not exist or be empty.
fn write_into(dest: &Path, files: &[(String, Vec<u8>)]) -> Result<(), String> {
    if dest.exists() {
        let empty = std::fs::read_dir(dest)
            .map_err(|e| format!("cannot read {}: {e}", dest.display()))?
            .next()
            .is_none();
        if !empty {
            return Err(format!(
                "{} already exists and is not empty",
                dest.display()
            ));
        }
    }
    for (rel, bytes) in files {
        let p = dest.join(rel);
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        }
        std::fs::write(&p, bytes).map_err(|e| format!("cannot write {rel}: {e}"))?;
    }
    Ok(())
}

/// Make a project from a template: `parent/name`, with the template's id for
/// a missing `name`. Without a `parent` it is the welcome project, kept in
/// the data dir.
pub fn create(
    cx: &Core,
    template: &str,
    parent: Option<&str>,
    name: Option<&str>,
) -> Result<Created, String> {
    match (parent, name) {
        (Some(parent), name) => instantiate(template, parent, name.unwrap_or(template)),
        (None, None) if template == WELCOME => welcome(cx),
        (None, _) => Err(format!(
            "{template} needs `parent`: the absolute folder the new project goes in"
        )),
    }
}

/// Make `parent/name` from a template.
fn instantiate(template: &str, parent: &str, name: &str) -> Result<Created, String> {
    valid_folder(name)?;
    let parent = Path::new(parent);
    if !parent.is_absolute() {
        return Err(format!(
            "parent folder must be absolute: {}",
            parent.display()
        ));
    }
    let parent =
        dunce::canonicalize(parent).map_err(|e| format!("parent folder unreachable: {e}"))?;
    if !parent.is_dir() {
        return Err(format!("parent is not a folder: {}", parent.display()));
    }
    let (info, files) = load(template)?;
    let dest = parent.join(name);
    write_into(&dest, &files)?;
    Ok(Created {
        root: dest.to_string_lossy().to_string(),
        main: info.main,
    })
}

/// The welcome project, written into the data dir the first time it is
/// asked for.
fn welcome(cx: &Core) -> Result<Created, String> {
    let dir = welcome_dir(cx.dirs().data());
    let (info, files) = load(WELCOME)?;
    if !dir.join(info.main.as_str()).is_file() {
        write_into(&dir, &files)?;
    }
    Ok(Created {
        root: dir.to_string_lossy().to_string(),
        main: info.main,
    })
}

/// The bundled interactive-widget package: every bundled template carries
/// the same bytes.
fn interactive_package() -> Result<&'static [u8], String> {
    TEMPLATES
        .iter()
        .flat_map(|(_, files)| files.iter())
        .find(|(rel, _)| *rel == INTERACTIVE_PACKAGE)
        .map(|(_, bytes)| *bytes)
        .ok_or_else(|| format!("this build carries no {INTERACTIVE_PACKAGE}"))
}

/// Writes the bundled `maleficium-interactive.sty` beside `main_rel` in
/// project `root_id` and returns its root-relative path. Refused when a file
/// of that name is already there: the project's own copy is never replaced.
pub fn add_interactive_package(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
) -> Result<String, String> {
    let rel = crate::fs::main_dir(main_rel).join(INTERACTIVE_PACKAGE);
    let abs = crate::fs::resolve_write(cx, root_id, rel.as_str())?;
    let bytes = interactive_package()?;
    let mut f = match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&abs)
    {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(format!("{rel} already exists; it is left as it is"));
        }
        Err(e) => return Err(format!("could not add {rel}: {e}")),
    };
    std::io::Write::write_all(&mut f, bytes).map_err(|e| format!("could not add {rel}: {e}"))?;
    crate::watch::mark_written(cx, &abs, bytes);
    Ok(rel.into_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = crate::test_scratch::dir(&format!("tpl-{name}"));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        dunce::canonicalize(&d).unwrap()
    }

    #[test]
    fn the_bundled_set_is_listed_without_the_welcome_project() {
        let ids: Vec<String> = list().templates.into_iter().map(|t| t.id).collect();
        for want in [
            "article",
            "assignment",
            "beamer",
            "book",
            "cv",
            "journal",
            "letter",
            "report",
            "resume",
        ] {
            assert!(
                ids.contains(&want.to_string()),
                "{want} missing from {ids:?}"
            );
        }
        assert!(!ids.contains(&WELCOME.to_string()));
        for t in list().templates {
            assert!(!t.name.is_empty() && !t.description.is_empty() && !t.category.is_empty());
            let (_, files) = load(&t.id).unwrap();
            assert!(
                files.iter().any(|(r, _)| r.as_str() == t.main.as_str()),
                "{} lacks its main",
                t.id
            );
        }
    }

    #[test]
    fn instantiate_writes_a_fresh_folder_and_refuses_a_used_one() {
        let parent = tmp("inst");
        let c = instantiate("report", &parent.to_string_lossy(), "thesis").unwrap();
        assert_eq!(c.main, "main.tex");
        let root = PathBuf::from(&c.root);
        assert!(root.join("chapters/introduction.tex").is_file());
        assert!(!root.join(MANIFEST).exists());
        let again = instantiate("report", &parent.to_string_lossy(), "thesis").unwrap_err();
        assert!(again.contains("not empty"), "{again}");
        let drive = cfg!(windows).then_some("C:x");
        for bad in ["", ".hidden", "a/b", "..", "x\0y"]
            .into_iter()
            .chain(drive)
        {
            assert!(
                instantiate("article", &parent.to_string_lossy(), bad).is_err(),
                "{bad:?}"
            );
        }
        let cwd = std::env::current_dir().unwrap();
        for rel in ["relative", "", ".", "..", "~/talks", "./x"] {
            let err = instantiate("beamer", rel, "stray-beamer").unwrap_err();
            assert!(
                err.contains("absolute") || err.contains("unreachable"),
                "{rel:?}: {err}"
            );
        }
        assert!(!cwd.join("stray-beamer").exists());
        std::fs::write(parent.join("file"), "x").unwrap();
        let not_dir = parent.join("file").to_string_lossy().to_string();
        assert!(
            instantiate("article", &not_dir, "p")
                .unwrap_err()
                .contains("not a folder")
        );
        assert!(instantiate("no-such", &parent.to_string_lossy(), "p").is_err());
        assert!(instantiate("../etc", &parent.to_string_lossy(), "p").is_err());
    }

    /// The shared style files reach every template that loads them: each
    /// embedded style or mark matches the single source, and shared/
    /// itself never embeds as a template.
    #[test]
    fn embedded_style_files_match_the_shared_source() {
        let shared =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../src-tauri/templates/shared");
        assert!(shared.is_dir(), "templates/shared missing");
        for (id, files) in TEMPLATES {
            assert_ne!(*id, "shared", "shared/ must not embed as a template");
            for (rel, bytes) in *files {
                if *rel == MANIFEST
                    || *rel == INTERACTIVE_PACKAGE
                    || !(rel.ends_with(".sty") || rel.ends_with(".pdf"))
                {
                    continue;
                }
                let want = std::fs::read(shared.join(rel))
                    .unwrap_or_else(|_| panic!("{id} embeds {rel}, absent from shared/"));
                assert_eq!(
                    *bytes,
                    want.as_slice(),
                    "{id}/{rel} differs from shared/{rel}"
                );
            }
        }
    }

    /// The interactive-widget package ships through the templates: every
    /// bundled template carries it, byte-identical to the one canonical
    /// file, and a project made from it holds it at the root.
    #[test]
    fn every_bundled_template_creates_a_project_holding_the_interactive_package() {
        let canon = std::fs::read(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../embed-runtime/tex/maleficium-interactive.sty"),
        )
        .unwrap();
        let text = String::from_utf8(canon.clone()).unwrap();
        assert!(text.contains("\\interactive"));
        assert!(TEMPLATES.len() >= 10);
        for (id, _) in TEMPLATES {
            let out = tmp(&format!("interactive-{id}"));
            let c = instantiate(id, &out.to_string_lossy(), "proj").unwrap();
            let have = std::fs::read(PathBuf::from(&c.root).join(INTERACTIVE_PACKAGE))
                .unwrap_or_else(|_| panic!("{id}: {INTERACTIVE_PACKAGE} not in the new project"));
            assert_eq!(have, canon, "{id}: package differs from interactive/");
        }
    }

    /// A project that lacks the package gets the bundled copy beside its
    /// main file, and never over a file of that name already there.
    #[test]
    fn a_project_without_the_interactive_package_gets_it_beside_its_main_file() {
        let cx = &Core::default();
        let dir = tmp("add-package");
        std::fs::create_dir_all(dir.join("paper")).unwrap();
        let (canon, id) = crate::grant_project(cx, &dir.to_string_lossy()).unwrap();

        assert_eq!(
            add_interactive_package(cx, &id, Utf8UnixPath::new("paper/main.tex")).unwrap(),
            "paper/maleficium-interactive.sty"
        );
        let added = std::fs::read(canon.join("paper").join(INTERACTIVE_PACKAGE)).unwrap();
        assert_eq!(added, interactive_package().unwrap());
        assert_eq!(
            add_interactive_package(cx, &id, Utf8UnixPath::new("main.tex")).unwrap(),
            INTERACTIVE_PACKAGE
        );

        std::fs::write(canon.join("paper").join(INTERACTIVE_PACKAGE), "% mine").unwrap();
        assert_eq!(
            add_interactive_package(cx, &id, Utf8UnixPath::new("paper/main.tex")).unwrap_err(),
            "paper/maleficium-interactive.sty already exists; it is left as it is"
        );
        assert_eq!(
            std::fs::read_to_string(canon.join("paper").join(INTERACTIVE_PACKAGE)).unwrap(),
            "% mine"
        );
        assert!(add_interactive_package(cx, &id, Utf8UnixPath::new("../main.tex")).is_err());
    }

    #[test]
    fn welcome_is_written_once_into_app_data() {
        let cx = &Core::default();
        let c = create(cx, WELCOME, None, None).unwrap();
        assert!(PathBuf::from(&c.root).starts_with(cx.dirs().data()));
        let main = PathBuf::from(&c.root).join(c.main.as_str());
        std::fs::write(&main, "edited").unwrap();
        assert_eq!(create(cx, WELCOME, None, None).unwrap(), c);
        assert_eq!(std::fs::read_to_string(&main).unwrap(), "edited");
        // Any other project goes in a folder the caller names.
        assert!(create(cx, "article", None, None).is_err());
        assert!(create(cx, WELCOME, None, Some("tour")).is_err());
        let parent = tmp("named");
        let c = create(cx, "article", Some(&parent.to_string_lossy()), None).unwrap();
        assert_eq!(PathBuf::from(c.root), parent.join("article"));
    }
}
