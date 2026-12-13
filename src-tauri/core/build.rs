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
/// shared by the desktop app and the MCP binary.
fn embed_templates() -> BuildResult {
    let root = env_path("CARGO_MANIFEST_DIR")?.join("../templates");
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

/// Embeds every built-in runtime as `EMBEDDED: &[(ref, runtime.json, files)]`:
/// each `embed-runtime/src/<name>/runtime.json` and its committed package in
/// `embed-runtime/built/<name>/` (`index.html` and its parts), by path. A
/// folder is the whole registration.
/// Every file under `dir`, as its `/`-separated path below it and its path.
fn package_files(dir: &Path, prefix: &str) -> BuildResult<Vec<(String, PathBuf)>> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .flatten()
    {
        let rel = format!("{prefix}{}", e.file_name().to_string_lossy());
        if e.path().is_dir() {
            out.extend(package_files(&e.path(), &format!("{rel}/"))?);
        } else {
            out.push((rel, e.path()));
        }
    }
    Ok(out)
}

fn embed_builtins() -> BuildResult {
    let root = env_path("CARGO_MANIFEST_DIR")?.join("../../embed-runtime");
    let src_dir = root.join("src");
    println!("cargo:rerun-if-changed={}", src_dir.display());
    let mut names: Vec<_> = std::fs::read_dir(&src_dir)
        .map_err(|e| format!("{}: {e}", src_dir.display()))?
        .flatten()
        .filter(|e| e.path().join("runtime.json").is_file())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    let mut src = String::from("const EMBEDDED: &[(&str, &str, PackageFiles)] = &[\n");
    for name in names {
        let manifest = src_dir.join(&name).join("runtime.json");
        let package = root.join("built").join(&name);
        let host = package.join("index.html");
        println!("cargo:rerun-if-changed={}", manifest.display());
        println!("cargo:rerun-if-changed={}", package.display());
        let text = std::fs::read_to_string(&manifest)
            .map_err(|e| format!("{}: {e}", manifest.display()))?;
        let m: serde_json::Value =
            serde_json::from_str(&text).map_err(|e| format!("{}: {e}", manifest.display()))?;
        if m["name"] != name.as_str() {
            return Err(format!("{}: name is not its folder", manifest.display()).into());
        }
        let major = m["version"]
            .as_str()
            .and_then(|v| v.split('.').next())
            .ok_or_else(|| format!("{}: no version", manifest.display()))?;
        if !host.is_file() {
            return Err(format!("{} missing: run npm run build:runtimes", host.display()).into());
        }
        let mut files = package_files(&package, "")?;
        files.sort();
        let mut list = String::new();
        for (rel, f) in &files {
            println!("cargo:rerun-if-changed={}", f.display());
            list.push_str(&format!(
                "        ({rel:?}, include_bytes!({:?})),\n",
                f.display().to_string()
            ));
        }
        src.push_str(&format!(
            "    ({:?}, include_str!({:?}), &[\n{list}    ]),\n",
            format!("{name}@{major}"),
            manifest.display().to_string(),
        ));
    }
    src.push_str("];\n");
    let out = env_path("OUT_DIR")?.join("builtins.rs");
    std::fs::write(&out, src).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(())
}

/// Embeds the kit build (`embed-runtime/built/kit/`, from `npm run
/// build:kit`) as `KIT_MODULES_JSON` and `KIT_SOURCES: &[(name, script)]`:
/// one entry per module `modules.json` lists.
fn embed_kit() -> BuildResult {
    let dir = env_path("CARGO_MANIFEST_DIR")?.join("../../embed-runtime/built/kit");
    let index = dir.join("modules.json");
    println!("cargo:rerun-if-changed={}", dir.display());
    println!("cargo:rerun-if-changed={}", index.display());
    let text = std::fs::read_to_string(&index)
        .map_err(|e| format!("{}: {e}; run npm run build:kit", index.display()))?;
    let m: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", index.display()))?;
    let names = m.as_object().ok_or("modules.json is not an object")?;
    let mut src = format!(
        "const KIT_MODULES_JSON: &str = include_str!({:?});\n",
        index.display().to_string()
    );
    src.push_str("const KIT_SOURCES: &[(&str, &str)] = &[\n");
    for name in names.keys() {
        let js = dir.join(format!("{name}.js"));
        println!("cargo:rerun-if-changed={}", js.display());
        if !js.is_file() {
            return Err(format!("{} missing: run npm run build:kit", js.display()).into());
        }
        writeln!(
            src,
            "    ({name:?}, include_str!({:?})),",
            js.display().to_string()
        )?;
    }
    src.push_str("];\n");
    let out = env_path("OUT_DIR")?.join("kit.rs");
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
    embed_builtins()?;
    embed_kit().map_err(|e| format!("kit: {e}"))?;
    Ok(())
}
