//! Project templates: the bundled set embedded in the binary, and the
//! user's own under app data. Instantiating writes one new project folder;
//! saving or importing a template writes only under app data.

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
    /// Saved or imported by the user (under app data), not bundled.
    #[serde(default)]
    pub user: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, schemars::JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct TemplateList {
    pub templates: Vec<TemplateInfo>,
    /// User template folders whose manifest could not be read.
    pub unreadable: Vec<String>,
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

/// Where the user's own templates live, under an app-data base.
fn user_dir(base: &Path) -> PathBuf {
    base.join("maleficium-templates")
}

/// Where the welcome project is kept, under an app-data base.
fn welcome_dir(base: &Path) -> PathBuf {
    base.join("maleficium-welcome")
}

/// A template's files as loaded: (relative path, bytes).
type Files = Vec<(String, Vec<u8>)>;

fn bundled(id: &str) -> Option<TemplateFiles> {
    TEMPLATES.iter().find(|(i, _)| *i == id).map(|(_, f)| *f)
}

fn manifest(bytes: &[u8], user: bool) -> Result<TemplateInfo, String> {
    let mut t: TemplateInfo =
        serde_json::from_slice(bytes).map_err(|e| format!("bad {MANIFEST}: {e}"))?;
    t.user = user;
    Ok(t)
}

/// Every template but the welcome project: bundled first, then the user's.
pub fn list() -> TemplateList {
    list_in(&super::data_base_dir())
}

fn list_in(base: &Path) -> TemplateList {
    let mut templates: Vec<TemplateInfo> = TEMPLATES
        .iter()
        .filter(|(id, _)| *id != WELCOME)
        .filter_map(|(_, files)| files.iter().find(|(r, _)| *r == MANIFEST))
        .filter_map(|(_, b)| manifest(b, false).ok())
        .collect();
    let mut unreadable = Vec::new();
    if let Ok(entries) = std::fs::read_dir(user_dir(base)) {
        let mut user: Vec<TemplateInfo> = Vec::new();
        for e in entries.flatten() {
            let path = e.path().join(MANIFEST);
            match std::fs::read(&path)
                .map_err(|e| e.to_string())
                .and_then(|b| manifest(&b, true))
            {
                Ok(t) => user.push(t),
                Err(err) => unreadable.push(format!("{}: {err}", e.file_name().to_string_lossy())),
            }
        }
        user.sort_by(|a, b| a.name.cmp(&b.name));
        templates.extend(user);
    }
    TemplateList {
        templates,
        unreadable,
    }
}

/// A template's manifest and files (manifest excluded), bundled or user.
fn load(base: &Path, id: &str) -> Result<(TemplateInfo, Files), String> {
    valid_id(id)?;
    if let Some(files) = bundled(id) {
        let (_, m) = files
            .iter()
            .find(|(r, _)| *r == MANIFEST)
            .ok_or_else(|| format!("template {id} has no {MANIFEST}"))?;
        let info = manifest(m, false)?;
        let body = files
            .iter()
            .filter(|(r, _)| *r != MANIFEST)
            .map(|(r, b)| (r.to_string(), b.to_vec()))
            .collect();
        return Ok((info, body));
    }
    let dir = user_dir(base).join(id);
    let info = manifest(
        &std::fs::read(dir.join(MANIFEST)).map_err(|_| format!("no template named {id}"))?,
        true,
    )?;
    let mut body = Vec::new();
    for rel in super::export::source_files(&dir)? {
        if rel != MANIFEST {
            let b = std::fs::read(dir.join(&rel)).map_err(|e| format!("cannot read {rel}: {e}"))?;
            body.push((rel, b));
        }
    }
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
        || name.contains(['/', '\\', '\0']);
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

/// Make `parent/name` from a template.
pub fn instantiate(template: &str, parent: &str, name: &str) -> Result<Created, String> {
    instantiate_in(&super::data_base_dir(), template, parent, name)
}

fn instantiate_in(
    base: &Path,
    template: &str,
    parent: &str,
    name: &str,
) -> Result<Created, String> {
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
    let (info, files) = load(base, template)?;
    let dest = parent.join(name);
    crate::widget_approval::refuse_store_overlap(&dest, &crate::widget_approval::store_base())?;
    write_into(&dest, &files)?;
    Ok(Created {
        root: dest.to_string_lossy().to_string(),
        main: info.main,
    })
}

/// The welcome project, written into app data the first time it is asked for.
pub fn welcome() -> Result<Created, String> {
    welcome_in(&super::data_base_dir())
}

fn welcome_in(base: &Path) -> Result<Created, String> {
    let dir = welcome_dir(base);
    let (info, files) = load(base, WELCOME)?;
    if !dir.join(info.main.as_str()).is_file() {
        write_into(&dir, &files)?;
    }
    Ok(Created {
        root: dir.to_string_lossy().to_string(),
        main: info.main,
    })
}

/// Copy `src`'s sources into a new user template.
fn store_template(base: &Path, src: &Path, info: TemplateInfo) -> Result<TemplateInfo, String> {
    valid_id(&info.id)?;
    if bundled(&info.id).is_some() || user_dir(base).join(&info.id).exists() {
        return Err(format!("a template named {} already exists", info.id));
    }
    let sources = super::export::source_files(src)?;
    if !sources.iter().any(|s| s == info.main.as_str()) {
        return Err(format!("{} is not a file of this project", info.main));
    }
    let mut files = Vec::with_capacity(sources.len() + 1);
    for rel in sources {
        let b = std::fs::read(src.join(&rel)).map_err(|e| format!("cannot read {rel}: {e}"))?;
        files.push((rel, b));
    }
    let manifest = serde_json::to_vec_pretty(&TemplateInfo {
        user: false,
        ..info.clone()
    })
    .map_err(|e| e.to_string())?;
    files.push((MANIFEST.to_string(), manifest));
    write_into(&user_dir(base).join(&info.id), &files)?;
    Ok(TemplateInfo { user: true, ..info })
}

/// Save a granted project as a user template.
pub fn save_project(cx: &Core, root_id: &str, info: TemplateInfo) -> Result<TemplateInfo, String> {
    store_template(
        &super::data_base_dir(),
        &super::fs::session_root(cx, root_id)?,
        info,
    )
}

/// Import any folder as a user template.
pub fn import_folder(dir: &str, info: TemplateInfo) -> Result<TemplateInfo, String> {
    import_folder_in(&super::data_base_dir(), dir, info)
}

fn import_folder_in(base: &Path, dir: &str, info: TemplateInfo) -> Result<TemplateInfo, String> {
    let d = Path::new(dir);
    if !d.is_absolute() || !d.is_dir() {
        return Err(format!("not a folder: {dir}"));
    }
    store_template(
        base,
        &dunce::canonicalize(d).map_err(|e| e.to_string())?,
        info,
    )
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
        let ids: Vec<String> = list_in(&tmp("list"))
            .templates
            .into_iter()
            .filter(|t| !t.user)
            .map(|t| t.id)
            .collect();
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
        for t in list_in(&tmp("list2")).templates.iter().filter(|t| !t.user) {
            assert!(!t.name.is_empty() && !t.description.is_empty() && !t.category.is_empty());
            let (_, files) = load(&tmp("load"), &t.id).unwrap();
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
        let base = tmp("inst-base");
        let instantiate = |t: &str, p: &str, n: &str| instantiate_in(&base, t, p, n);
        let c = instantiate("report", &parent.to_string_lossy(), "thesis").unwrap();
        assert_eq!(c.main, "main.tex");
        let root = PathBuf::from(&c.root);
        assert!(root.join("chapters/introduction.tex").is_file());
        assert!(!root.join(MANIFEST).exists());
        let again = instantiate("report", &parent.to_string_lossy(), "thesis").unwrap_err();
        assert!(again.contains("not empty"), "{again}");
        for bad in ["", ".hidden", "a/b", "..", "x\0y"] {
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

    #[test]
    fn saved_templates_list_and_instantiate_and_ids_stay_unique() {
        let base = tmp("save-base");
        let proj = tmp("save-src");
        std::fs::write(proj.join("paper.tex"), "\\documentclass{article}").unwrap();
        std::fs::create_dir_all(proj.join(".git")).unwrap();
        std::fs::write(proj.join("paper.aux"), "x").unwrap();
        let id = format!("mine-{}", std::process::id());
        let info = TemplateInfo {
            id: id.clone(),
            name: "Mine".into(),
            description: "d".into(),
            category: "Your templates".into(),
            main: "paper.tex".into(),
            user: false,
        };
        let saved = import_folder_in(&base, &proj.to_string_lossy(), info.clone()).unwrap();
        assert!(saved.user);
        assert!(
            list_in(&base)
                .templates
                .iter()
                .any(|t| t.id == id && t.user)
        );
        assert!(
            import_folder_in(&base, &proj.to_string_lossy(), info.clone())
                .unwrap_err()
                .contains("already exists")
        );
        let bundled_id = TemplateInfo {
            id: "article".into(),
            ..info.clone()
        };
        assert!(import_folder_in(&base, &proj.to_string_lossy(), bundled_id).is_err());
        let wrong_main = TemplateInfo {
            id: format!("{id}-b"),
            main: "gone.tex".into(),
            ..info
        };
        assert!(import_folder_in(&base, &proj.to_string_lossy(), wrong_main).is_err());
        let out = tmp("save-out");
        let c = instantiate_in(&base, &id, &out.to_string_lossy(), "copy").unwrap();
        let root = PathBuf::from(c.root);
        assert!(root.join("paper.tex").is_file());
        assert!(!root.join("paper.aux").exists() && !root.join(".git").exists());
    }

    /// The shared style files reach every template that loads them: each
    /// embedded style or mark matches the single source, and shared/
    /// itself never embeds as a template.
    #[test]
    fn embedded_style_files_match_the_shared_source() {
        let shared = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../templates/shared");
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
        for macro_name in ["\\interactiveruntime", "\\interactive", "\\maleficiumtheme"] {
            assert!(text.contains(macro_name), "{macro_name} missing");
        }
        assert!(TEMPLATES.len() >= 10);
        for (id, _) in TEMPLATES {
            let out = tmp(&format!("interactive-{id}"));
            let c = instantiate_in(&out, id, &out.to_string_lossy(), "proj").unwrap();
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
        let base = tmp("welcome");
        let c = welcome_in(&base).unwrap();
        assert!(PathBuf::from(&c.root).starts_with(&base));
        let main = PathBuf::from(&c.root).join(c.main.as_str());
        std::fs::write(&main, "edited").unwrap();
        assert_eq!(welcome_in(&base).unwrap(), c);
        assert_eq!(std::fs::read_to_string(&main).unwrap(), "edited");
    }
}
