use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use typed_path::Utf8UnixPathBuf;

/// Every file under `dir`, relative, sorted.
fn files(dir: &Path, rel: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir.join(rel))
        .expect("templates dir readable")
        .flatten()
        .collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let r = rel.join(e.file_name());
        if e.file_type().expect("file type").is_dir() {
            files(dir, &r, out);
        } else {
            out.push(r);
        }
    }
}

/// The single source for style files several templates load: overlaid
/// into each template's embedded files at build time, so the repo holds
/// one copy while instantiated projects stay self-contained.
const SHARED_DIR: &str = "shared";
/// Which shared file each template embeds (see the file's header); also
/// read by e2e/templates.py.
const OVERLAY: &str = "overlay.txt";

/// The overlay map: (path relative to shared/, template ids or None for all).
fn overlay(shared: &Path) -> Vec<(String, Option<Vec<String>>)> {
    let path = shared.join(OVERLAY);
    println!("cargo:rerun-if-changed={}", path.display());
    let text = std::fs::read_to_string(&path).expect("templates/shared/overlay.txt readable");
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let (file, ids) = l
                .split_once(':')
                .unwrap_or_else(|| panic!("overlay.txt: no `:` in `{l}`"));
            let ids = ids.trim();
            let ids = (ids != "*").then(|| ids.split_whitespace().map(String::from).collect());
            (file.trim().to_string(), ids)
        })
        .collect()
}

/// Embeds `templates/<id>/**` as `TEMPLATES: &[(id, &[(rel path, bytes)])]`,
/// shared by the desktop app and the MCP binary.
fn embed_templates() {
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../templates");
    println!("cargo:rerun-if-changed={}", root.display());
    let shared = root.join(SHARED_DIR);
    println!("cargo:rerun-if-changed={}", shared.display());
    let map = overlay(&shared);
    let mut ids: Vec<_> = std::fs::read_dir(&root)
        .expect("templates dir readable")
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
        files(&dir, Path::new(""), &mut list);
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
                .expect("an overlay entry names a file")
                .to_string_lossy()
                .to_string();
            assert!(
                !rels.iter().any(|(r, _)| *r == name),
                "template {id} carries its own {name}; {SHARED_DIR}/{OVERLAY} names its source"
            );
            assert!(src.is_file(), "overlay.txt names {file}, which is missing");
            rels.push((name, src));
        }
        rels.sort_by(|a, b| a.0.cmp(&b.0));
        writeln!(src, "    ({id:?}, &[").unwrap();
        for (rel, abs) in rels {
            println!("cargo:rerun-if-changed={}", abs.display());
            writeln!(
                src,
                "        ({rel:?}, include_bytes!({:?})),",
                abs.display().to_string()
            )
            .unwrap();
        }
        src.push_str("    ]),\n");
    }
    src.push_str("];\n");
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("templates.rs");
    std::fs::write(out, src).expect("templates table written");
}

/// Embeds every built-in runtime as `EMBEDDED: &[(ref, runtime.json, files)]`:
/// each `embed-runtime/src/<name>/runtime.json` and its committed package in
/// `embed-runtime/built/<name>/` (`index.html` and its parts), by path. A
/// folder is the whole registration.
/// Every file under `dir`, as its `/`-separated path below it and its path.
fn package_files(dir: &Path, prefix: &str) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .flatten()
    {
        let rel = format!("{prefix}{}", e.file_name().to_string_lossy());
        if e.path().is_dir() {
            out.extend(package_files(&e.path(), &format!("{rel}/")));
        } else {
            out.push((rel, e.path()));
        }
    }
    out
}

fn embed_builtins() {
    let root =
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../embed-runtime");
    let src_dir = root.join("src");
    println!("cargo:rerun-if-changed={}", src_dir.display());
    let mut names: Vec<_> = std::fs::read_dir(&src_dir)
        .expect("embed-runtime/src readable")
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
        let text = std::fs::read_to_string(&manifest).expect("runtime.json readable");
        let m: serde_json::Value =
            serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", manifest.display()));
        assert_eq!(
            m["name"],
            name.as_str(),
            "{}: name is not its folder",
            manifest.display()
        );
        let major = m["version"]
            .as_str()
            .and_then(|v| v.split('.').next())
            .unwrap_or_else(|| panic!("{}: no version", manifest.display()));
        assert!(
            host.is_file(),
            "{} missing: run npm run build:runtimes",
            host.display()
        );
        let mut files = package_files(&package, "");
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
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("builtins.rs");
    std::fs::write(out, src).expect("builtins table written");
}

/// Embeds the kit build (`embed-runtime/built/kit/`, from `npm run
/// build:kit`) as `KIT_MODULES_JSON` and `KIT_SOURCES: &[(name, script)]`:
/// one entry per module `modules.json` lists.
fn embed_kit() -> Result<(), Box<dyn std::error::Error>> {
    let dir =
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR")?).join("../../embed-runtime/built/kit");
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
    let out = PathBuf::from(std::env::var("OUT_DIR")?).join("kit.rs");
    std::fs::write(out, src)?;
    Ok(())
}

fn main() {
    embed_templates();
    embed_builtins();
    if let Err(e) = embed_kit() {
        panic!("kit: {e}");
    }
}
