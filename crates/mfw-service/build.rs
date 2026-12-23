use std::error::Error;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use typed_path::Utf8UnixPathBuf;

type BuildResult<T = ()> = Result<T, Box<dyn Error>>;

/// `$<name>` as a path.
fn env_path(name: &str) -> BuildResult<PathBuf> {
    Ok(PathBuf::from(
        std::env::var(name).map_err(|e| format!("{name}: {e}"))?,
    ))
}

/// Every file under `dir`, relative, sorted.
fn files(dir: &Path, rel: &Path, out: &mut Vec<PathBuf>) -> BuildResult {
    let path = dir.join(rel);
    let mut entries: Vec<_> = std::fs::read_dir(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .flatten()
        .collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let r = rel.join(e.file_name());
        let kind = e
            .file_type()
            .map_err(|err| format!("{}: {err}", e.path().display()))?;
        if kind.is_dir() {
            files(dir, &r, out)?;
        } else {
            out.push(r);
        }
    }
    Ok(())
}

/// The single source for style files several templates load: overlaid
/// into each template's embedded files at build time, so the repo holds
/// one copy while instantiated projects stay self-contained.
const SHARED_DIR: &str = "shared";
/// Which shared file each template embeds (see the file's header); also
/// read by e2e/templates.py.
const OVERLAY: &str = "overlay.txt";

/// The overlay map: (path relative to shared/, template ids or None for all).
fn overlay(shared: &Path) -> BuildResult<Vec<(String, Option<Vec<String>>)>> {
    let path = shared.join(OVERLAY);
    println!("cargo:rerun-if-changed={}", path.display());
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let (file, ids) = l
                .split_once(':')
                .ok_or_else(|| format!("{}: no `:` in `{l}`", path.display()))?;
            let ids = ids.trim();
            let ids = (ids != "*").then(|| ids.split_whitespace().map(String::from).collect());
            Ok((file.trim().to_string(), ids))
        })
        .collect()
}

/// Embeds `templates/<id>/**` as `TEMPLATES: &[(id, &[(rel path, bytes)])]`,
/// shared by the desktop app and the command line.
fn embed_templates() -> BuildResult {
    let root = env_path("CARGO_MANIFEST_DIR")?.join("../../src-tauri/templates");
    println!("cargo:rerun-if-changed={}", root.display());
    let shared = root.join(SHARED_DIR);
    println!("cargo:rerun-if-changed={}", shared.display());
    let map = overlay(&shared)?;
    let mut ids: Vec<_> = std::fs::read_dir(&root)
        .map_err(|e| format!("{}: {e}", root.display()))?
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|id| id != SHARED_DIR)
        .collect();
    ids.sort();
    let mut src = String::from(
        "/// One template's files: (relative path, bytes).\n\
         pub type TemplateFiles = &'static [(&'static str, &'static [u8])];\n\
         pub static TEMPLATES: &[(&str, TemplateFiles)] = &[\n",
    );
    for id in ids {
        let dir = root.join(&id);
        let mut list = Vec::new();
        files(&dir, Path::new(""), &mut list)?;
        let mut rels: Vec<(String, PathBuf)> = list
            .into_iter()
            .map(|rel| {
                let s = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Utf8UnixPathBuf>()
                    .into_string();
                (s, dir.join(&rel))
            })
            .collect();
        for (file, ids) in &map {
            if !ids.as_ref().is_none_or(|ids| ids.contains(&id)) {
                continue;
            }
            let src = shared.join(file);
            let name = Path::new(file)
                .file_name()
                .ok_or_else(|| format!("{OVERLAY}: `{file}` names no file"))?
                .to_string_lossy()
                .to_string();
            if rels.iter().any(|(r, _)| *r == name) {
                return Err(format!(
                    "template {id} carries its own {name}; {SHARED_DIR}/{OVERLAY} names its source"
                )
                .into());
            }
            if !src.is_file() {
                return Err(format!("{OVERLAY} names {file}, which is missing").into());
            }
            rels.push((name, src));
        }
        rels.sort_by(|a, b| a.0.cmp(&b.0));
        writeln!(src, "    ({id:?}, &[")?;
        for (rel, abs) in rels {
            println!("cargo:rerun-if-changed={}", abs.display());
            writeln!(
                src,
                "        ({rel:?}, include_bytes!({:?})),",
                abs.display().to_string()
            )?;
        }
        src.push_str("    ]),\n");
    }
    src.push_str("];\n");
    let out = env_path("OUT_DIR")?.join("templates.rs");
    std::fs::write(&out, src).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(())
}

/// Passes `pins.toml`'s `[bundle]` url and digest to `env!` as
/// `MFW_BUNDLE_URL` and `MFW_BUNDLE_DIGEST`.
fn embed_pins() -> BuildResult {
    let path = env_path("CARGO_MANIFEST_DIR")?.join("../../pins.toml");
    println!("cargo:rerun-if-changed={}", path.display());
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut section = "";
    let mut found = Vec::new();
    for (n, line) in text.lines().map(str::trim).enumerate() {
        if line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name;
        } else if let Some((key, value)) = line.split_once('=') {
            let key = key.trim();
            if section == "bundle" && matches!(key, "url" | "digest") {
                // One non-empty "string", then only whitespace or a # comment.
                let value = value
                    .trim_start()
                    .strip_prefix('"')
                    .and_then(|v| v.split_once('"'))
                    .filter(|(v, rest)| {
                        !v.is_empty() && matches!(rest.trim().chars().next(), None | Some('#'))
                    })
                    .map(|(v, _)| v)
                    .ok_or_else(|| {
                        format!(
                            "{}:{}: {key} wants one non-empty quoted string",
                            path.display(),
                            n + 1
                        )
                    })?;
                println!("cargo:rustc-env=MFW_BUNDLE_{}={value}", key.to_uppercase());
                found.push(key);
            }
        }
    }
    match ["url", "digest"].into_iter().find(|k| !found.contains(k)) {
        Some(k) => Err(format!("{}: no [bundle] {k}", path.display()).into()),
        None => Ok(()),
    }
}

fn main() -> BuildResult {
    embed_pins()?;
    embed_templates()?;
    Ok(())
}
