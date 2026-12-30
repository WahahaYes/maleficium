//! The author's reader stylesheet: `\maleficiumpage{style=reader.css}`
//! names a CSS file that the reader page applies after the theme's tokens, in
//! the app's Article tab and every export. It is checked before any
//! of it is written:
//!
//! - no `@import`: the file it loads would not be there offline;
//! - no other way to load a file than `url()`: `image-set()` takes a bare address,
//!   and escapes in a function's name would hide which one it is;
//! - nothing that leaves the `<style>` element: `</` is refused;
//! - `url()` takes a `data:` image or font, or a file (relative to the
//!   stylesheet), which is inlined as a `data:` URI so the page needs no
//!   network and no extra files. A remote one is refused.
//!
//! A refusal is a plain message for the export's warnings; the page then
//! keeps the theme alone.

use crate::widgets::joined;
use base64::Engine as _;
use mfw_project::guard;
use mfw_structure::patterns;
use std::path::{Path, PathBuf};

/// What the stylesheet may not contain, with the reason a refusal gives.
const REFUSED: &[(&str, &str)] = &[
    ("</", "`</` would end the page's style element"),
    (
        "@import",
        "@import loads another stylesheet; put its rules in this file",
    ),
    (
        "image-set(",
        "image-set() loads pictures; name one with url()",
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
    if let Some(name) = patterns::CSS_ESCAPED_FUNCTION.find(&css) {
        return Err(format!(
            "reader style `{style}` is not applied: `{}` hides a function's name; write it without `\\`",
            name.as_str()
        ));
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
