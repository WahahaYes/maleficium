//! Project templates: the bundled set embedded in the binary.
//! Instantiating writes one new project folder.

use crate::{Dirs, guard};
use typed_path::Utf8UnixPathBuf;

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

include!(concat!(env!("OUT_DIR"), "/templates.rs"));

const MANIFEST: &str = "template.json";
/// The first-run tour: bundled, instantiable, never listed.
const WELCOME: &str = "welcome";

/// A template as the gallery shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TemplateInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    pub category: String,
    /// Root-relative main file.
    #[ts(as = "String")]
    pub main: Utf8UnixPathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TemplateList {
    pub templates: Vec<TemplateInfo>,
}

/// A project made from a template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Created {
    /// Absolute path of the new project folder.
    pub path: String,
    /// Root-relative main file.
    #[ts(as = "String")]
    pub main: Utf8UnixPathBuf,
    /// Whether anything was written: the welcome project may have been there.
    #[serde(skip)]
    pub written: bool,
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

/// A bundled template's manifest and its files (manifest excluded) with those
/// of `beside_main`, the main file last: once it is there, so is the rest.
fn load(id: &str, beside_main: &[(&str, &[u8])]) -> Result<(TemplateInfo, Files), String> {
    valid_id(id)?;
    let files = bundled(id).ok_or_else(|| format!("no template named {id}"))?;
    let (_, m) = files
        .iter()
        .find(|(r, _)| *r == MANIFEST)
        .ok_or_else(|| format!("template {id} has no {MANIFEST}"))?;
    let info = manifest(m)?;
    let beside = beside_main
        .iter()
        .map(|(name, b)| (info.main.with_file_name(name).into_string(), b.to_vec()));
    let mut body: Files = files
        .iter()
        .filter(|(r, _)| *r != MANIFEST)
        .map(|(r, b)| (r.to_string(), b.to_vec()))
        .chain(beside)
        .collect();
    body.sort_by_key(|(r, _)| *r == info.main.as_str());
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
/// the data dir and written once. The files `beside_main`, by name, go beside
/// its main file.
pub fn create(
    dirs: &Dirs,
    template: &str,
    parent: Option<&str>,
    name: Option<&str>,
    beside_main: &[(&str, &[u8])],
) -> Result<Created, String> {
    match (parent, name) {
        (Some(parent), name) => {
            instantiate(template, parent, name.unwrap_or(template), beside_main)
        }
        (None, None) if template == WELCOME => welcome(dirs, beside_main),
        (None, _) => Err(format!(
            "{template} needs `parent`: the absolute folder the new project goes in"
        )),
    }
}

/// Make `parent/name` from a template.
fn instantiate(
    template: &str,
    parent: &str,
    name: &str,
    beside_main: &[(&str, &[u8])],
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
        guard::canonicalize(parent).map_err(|e| format!("parent folder unreachable: {e}"))?;
    if !parent.is_dir() {
        return Err(format!("parent is not a folder: {}", parent.display()));
    }
    let (info, files) = load(template, beside_main)?;
    let dest = parent.join(name);
    write_into(&dest, &files)?;
    Ok(Created {
        path: dest.to_string_lossy().to_string(),
        main: info.main,
        written: true,
    })
}

/// The welcome project, written into the data dir the first time it is
/// asked for.
fn welcome(dirs: &Dirs, beside_main: &[(&str, &[u8])]) -> Result<Created, String> {
    let dir = welcome_dir(dirs.data());
    let (info, files) = load(WELCOME, beside_main)?;
    let written = !dir.join(info.main.as_str()).is_file();
    if written {
        write_into(&dir, &files)?;
    }
    Ok(Created {
        path: dir.to_string_lossy().to_string(),
        main: info.main,
        written,
    })
}
