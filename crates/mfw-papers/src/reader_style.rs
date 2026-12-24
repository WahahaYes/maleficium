//! The author's reader stylesheet: `\maleficiumreaderstyle{reader.css}`
//! names a CSS file that the reader page applies after the theme's tokens, in
//! the app's article view and every export profile. It is checked before any
//! of it is written:
//!
//! - no `@import`: the file it loads would not be there offline;
//! - nothing that leaves the `<style>` element: `</` is refused;
//! - `url()` takes a `data:` image or font, or a file (relative to the
//!   stylesheet), which is inlined as a `data:` URI so the page needs no
//!   network and no extra files in any profile. A remote one is refused.
//!
//! A refusal is a plain message for the export's warnings; the page then
//! keeps the theme alone.

use crate::widgets::joined;
use base64::Engine as _;
use mfw_project::guard;
use std::path::{Path, PathBuf};

/// What the stylesheet may not contain, with the reason a refusal gives.
const REFUSED: &[(&str, &str)] = &[
    ("</", "`</` would end the page's style element"),
    (
        "@import",
        "@import loads another stylesheet; put its rules in this file",
    ),
];

/// The media type of a file `url()` may inline, by extension.
fn media_type(path: &str) -> Option<&'static str> {
    let ext = path.rsplit('.').next()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        _ => return None,
    })
}

/// The stylesheet `style`, named from `main_dir`, the main file's folder in
/// the project `root`: checked, with every `url()` file inlined, CSS ready to
/// follow the theme's. Adds the files it reads to `files`, by canonical path.
/// `Err` is the plain reason it was not applied.
pub fn load(
    root: &Path,
    main_dir: &str,
    style: &str,
    files: &mut Vec<PathBuf>,
) -> Result<String, String> {
    let mut read = |path: &str| {
        let file = guard::resolved(&root.join(path));
        // A pipe or a device would hold the export up.
        if !file.is_file() {
            return Err(String::from("there is no such file"));
        }
        let bytes = std::fs::read(&file).map_err(|e| e.to_string())?;
        files.push(file);
        Ok(bytes)
    };
    let path = joined(main_dir, style);
    if !path.to_ascii_lowercase().ends_with(".css") {
        return Err(format!("reader style `{style}` is not a .css file"));
    }
    let bytes = read(&path).map_err(|e| format!("reader style `{style}` cannot be read: {e}"))?;
    let css = String::from_utf8(bytes)
        .map_err(|_| format!("reader style `{style}` is not UTF-8 text"))?;
    let lower = css.to_ascii_lowercase();
    for (needle, why) in REFUSED {
        if lower.contains(needle) {
            return Err(format!("reader style `{style}` is not applied: {why}"));
        }
    }
    let css_dir = path.rsplit_once('/').map_or("", |(dir, _)| dir);
    inline_urls(&css, css_dir, read)
        .map_err(|e| format!("reader style `{style}` is not applied: {e}"))
}

/// `css`, a file of the folder `css_dir`, with each `url(...)` checked and every
/// file inlined through `read`.
pub(crate) fn inline_urls(
    css: &str,
    css_dir: &str,
    mut read: impl FnMut(&str) -> Result<Vec<u8>, String>,
) -> Result<String, String> {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    loop {
        let Some(at) = rest.to_ascii_lowercase().find("url(") else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..at]);
        let after = &rest[at + 4..];
        let close = after
            .find(')')
            .ok_or_else(|| "a url( is never closed".to_string())?;
        let raw = after[..close].trim();
        let target = raw
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .or_else(|| raw.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
            .unwrap_or(raw)
            .trim();
        let lower = target.to_ascii_lowercase();
        if let Some(kind) = lower.strip_prefix("data:") {
            if !(kind.starts_with("image/") || kind.starts_with("font/")) {
                return Err(format!(
                    "url({}) is a data: URI that is neither an image nor a font",
                    short(target)
                ));
            }
            out.push_str(&format!("url(\"{}\")", target.replace('"', "%22")));
        } else if target.is_empty() || target.starts_with('#') {
            return Err(format!("url({}) names no file", short(target)));
        } else if target.starts_with("//") || has_scheme(target) {
            return Err(format!(
                "url({}) is remote; the reader works offline, so save the file beside the stylesheet",
                short(target)
            ));
        } else {
            let path = target.split(['?', '#']).next().unwrap_or(target);
            let mime = media_type(path).ok_or_else(|| {
                format!("url({path}) is not a font or image file this page can inline")
            })?;
            let bytes = read(&joined(css_dir, path)).map_err(|e| format!("url({path}): {e}"))?;
            let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
            out.push_str(&format!("url(\"data:{mime};base64,{b64}\")"));
        }
        rest = &after[close + 1..];
    }
    Ok(out)
}

/// `scheme:` at the start, as a URL parser would see it.
fn has_scheme(s: &str) -> bool {
    let Some((scheme, _)) = s.split_once(':') else {
        return false;
    };
    let mut chars = scheme.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

fn short(s: &str) -> String {
    if s.chars().count() > 60 {
        format!("{}…", s.chars().take(60).collect::<String>())
    } else {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn files(list: &[(&str, &[u8])]) -> BTreeMap<String, Vec<u8>> {
        list.iter()
            .map(|(k, v)| (k.to_string(), v.to_vec()))
            .collect()
    }

    fn inline(css: &str, dir: &str, fs: &BTreeMap<String, Vec<u8>>) -> Result<String, String> {
        inline_urls(css, dir, |p| {
            fs.get(p).cloned().ok_or_else(|| format!("no file {p}"))
        })
    }

    #[test]
    fn files_inline_as_data_and_data_uris_pass() {
        let fs = files(&[("style/fonts/a.woff2", b"WOF2"), ("style/bg.png", b"PNG!")]);
        let out = inline(
            "@font-face{src:url(fonts/a.woff2) format('woff2')}\n.m-reader{background:url('./bg.png?v=2')}\n.x{background:URL(\"data:image/svg+xml,%3Csvg%3E\")}",
            "style",
            &fs,
        )
        .unwrap();
        assert!(
            out.contains("url(\"data:font/woff2;base64,V09GMg==\") format('woff2')"),
            "{out}"
        );
        assert!(
            out.contains("url(\"data:image/png;base64,UE5HIQ==\")"),
            "{out}"
        );
        assert!(
            out.contains("url(\"data:image/svg+xml,%3Csvg%3E\")"),
            "{out}"
        );
        assert!(!out.contains("fonts/a.woff2"));
    }

    #[test]
    fn remote_and_unknown_urls_are_refused_plainly() {
        let fs = files(&[("a.png", b"x"), ("notes.txt", b"x")]);
        for (css, says) in [
            (
                ".a{background:url(https://cdn.example.com/x.png)}",
                "is remote",
            ),
            (".a{background:url(//cdn.example.com/x.png)}", "is remote"),
            (".a{background:url(notes.txt)}", "not a font or image"),
            (
                ".a{background:url(data:text/html,x)}",
                "neither an image nor a font",
            ),
            (".a{background:url(missing.png)}", "no file missing.png"),
            (".a{background:url(a.png}", "never closed"),
        ] {
            let e = inline(css, "", &fs).unwrap_err();
            assert!(e.contains(says), "{css}: {e}");
        }
    }

    #[test]
    fn a_stylesheet_loads_and_refusals_name_the_reason() {
        let dir = mfw_project::test_scratch::dir("reader-style");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("proj/paper")).unwrap();
        std::fs::create_dir_all(dir.join("shared")).unwrap();
        let dir = dunce::canonicalize(&dir).unwrap();
        let root = dir.join("proj");
        let mut files = Vec::new();
        let mut load = |style: &str| super::load(&root, "paper", style, &mut files);
        std::fs::write(dir.join("shared/a.woff2"), b"WOF2").unwrap();
        let sheet = ".m-reader{--m-color-bg:#FAF3E8}\n@font-face{font-family:A;src:url(a.woff2)}";
        std::fs::write(dir.join("shared/reader.css"), sheet).unwrap();
        // The files may be outside the project, by either kind of path.
        let absolute = dir
            .join("shared/reader.css")
            .to_string_lossy()
            .replace('\\', "/");
        for style in ["../../shared/reader.css", &absolute] {
            let css = load(style).unwrap();
            assert!(css.contains("--m-color-bg:#FAF3E8") && css.contains("data:font/woff2"));
        }

        for (body, says) in [
            ("@import url(x.css);", "@import"),
            ("/* fine */ .a{} </style><script>", "`</`"),
        ] {
            std::fs::write(root.join("paper/bad.css"), body).unwrap();
            let e = load("bad.css").unwrap_err();
            assert!(
                e.contains("is not applied") && e.contains(says),
                "{body}: {e}"
            );
        }
        assert!(load("missing.css").unwrap_err().contains("cannot be read"));
        assert!(load("r.txt").unwrap_err().contains("not a .css file"));
        assert_eq!(
            files[..2],
            ["shared/reader.css", "shared/a.woff2"].map(|f| dir.join(f))
        );
    }
}
