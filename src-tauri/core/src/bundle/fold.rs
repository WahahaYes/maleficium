//! Folding a widget into one inline document, and the policies the reader
//! page carries.
//!
//! Every widget of an exported bundle is one self-contained html document in
//! every profile (browser export spike, 2026-09-30): the scripts, styles and
//! files its page names inline, nothing loaded by path, so it behaves the
//! same for any base URL and from file://. A file only a script names cannot
//! be seen from here; the exporter warns of every file nothing named.

use base64::Engine;
use maleficium_structure::patterns;
use regex::{Captures, Regex};
use std::collections::BTreeSet;

/// The reader page of a folder bundle. Its widgets are documents of their
/// own and do not inherit it. `frame-src` lets one frame any https page, and
/// `data:` and `blob:` let it save a file: Firefox and WebKit hold a download
/// to this directive. A `data:` or `blob:` page of a widget never has the site's
/// origin.
pub const FOLDER_READER_POLICY: &str = "default-src 'none'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; connect-src 'self'; frame-src 'self' https: data: blob:; object-src 'none'; form-action 'none'; base-uri 'none'";

/// The reader page of the app's Article tab, which runs a project's widgets
/// without asking. Every widget inherits it: it names no host, and
/// `frame-src` lists none a widget could navigate its own frame to. The app's
/// window holds what no policy does (`src-tauri/src/offline.rs`).
pub const ARTICLE_TAB_POLICY: &str = "default-src 'unsafe-inline' 'unsafe-eval' data: blob:; frame-src blob:; form-action 'none'; base-uri 'none'";

/// The most a widget's page and the files it names may be together.
const MAX_BYTES: u64 = 64 * 1024 * 1024;

pub const CHARSET_META: &str = "<meta charset=\"utf-8\">";

/// The policy meta of a page, for the first place in its `<head>`.
pub fn meta_csp(policy: &str) -> String {
    format!("<meta http-equiv=\"Content-Security-Policy\" content=\"{policy}\">")
}

/// The policy a page's first meta CSP carries (tests read the page's own
/// policy, not its script text).
#[cfg(test)]
pub(crate) fn policy_of(html: &str) -> &str {
    let tag = "<meta http-equiv=\"Content-Security-Policy\" content=\"";
    html.split_once(tag)
        .and_then(|(_, rest)| rest.split_once('"'))
        .map_or("", |(p, _)| p)
}

/// What every widget document runs first.
///
/// The guard: a page opened at its own address has its site's origin, so it
/// shows itself in a sandboxed frame of the same address instead, and
/// nothing the author wrote runs outside one. A host may refuse the write
/// (`require-trusted-types-for 'script'`): the page then stops there. A host
/// that bans inline scripts but allows its own files bans the guard too, and
/// the reader's script with it, so no widget mounts there.
///
/// The theme: it asks the host for the page's (`theme`), and puts each one
/// the host sends on the root element: `data-theme`, `color-scheme` and the
/// tokens as custom properties. It listens before any script of the author's,
/// which can read the new values from the root as it hears the same message.
///
/// The height reporter: the host owns the frame's width, the widget's
/// content owns its height. Once the page has loaded and has its theme, it
/// posts the document's laid-out height as
/// `size {height}`, and again whenever that changes by 2 px or more, at most
/// every 30 ms. The first height is posted even when it is 0, as in a page of
/// only fixed content: a host shows a widget on it.
/// It wakes on a resize, a DOM change, the load and every message, and on
/// timers, not animation frames: Chromium
/// holds animation frames and resize observations in an off-screen
/// cross-origin frame, which left widgets below the fold at the recorded
/// shape until scrolled to, and the page jumping then. The root element's
/// box is measured, not `scrollHeight`: a document that fills its frame
/// (`height: 100%`) reports the frame's own height and never grows it.
///
/// The blocked address: the first one a policy keeps the widget from
/// (`blocked {address}`), which the app's Article tab shows on the figure.
const WIDGET_FRAME: &str = include_str!("../../../../embed-runtime/reader/widget-frame.js");

/// A widget's document: the exporter's own doctype, charset and
/// [`WIDGET_FRAME`], then `page` as written. Nothing in `page` can come
/// before the guard, whatever its markup.
pub fn widget_document(page: &str) -> String {
    format!("<!doctype html>{CHARSET_META}<script>{WIDGET_FRAME}</script>{page}")
}

/// Escapes text for a double-quoted html attribute.
pub fn attr(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Escapes text for html element content.
pub fn text(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// The media type the extension of `path` stands for; without one, or with an
/// unknown one, it is opaque bytes.
pub fn mime_for(path: &str) -> &'static str {
    let ext = path.rsplit_once('.').map_or("", |(_, ext)| ext);
    match ext.to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "glb" => "model/gltf-binary",
        "gltf" => "model/gltf+json",
        "stl" => "model/stl",
        "obj" => "model/obj",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "ogv" => "video/ogg",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "csv" => "text/csv",
        "tsv" => "text/tab-separated-values",
        "txt" => "text/plain",
        "json" => "application/json",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "html" | "htm" => "text/html",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "wasm" => "application/wasm",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

fn data_url(mime: &str, bytes: &[u8]) -> String {
    format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

/// Whether a file of a widget's folder is a readme or a licence, which no
/// page is expected to name: `README.md`, `LICENSE-MIT`, `fonts/OFL.txt`.
pub fn is_metadata(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    name.split(['.', '-', '_'])
        .any(|word| matches!(word, "readme" | "license" | "licence" | "ofl"))
}

/// Reads one file by its `/`-separated path, up to the given number of
/// bytes.
pub type Read<'a> = &'a dyn Fn(&str, u64) -> Result<Vec<u8>, NotRead>;

/// Why a file is not read.
pub enum NotRead {
    /// There is none.
    Missing,
    /// It is a hidden file, which no page may carry.
    Hidden,
}

/// A page with the files it names inlined.
#[derive(Debug, Default)]
pub struct Folded {
    pub html: String,
    /// The files it holds, by path, the page's own included.
    pub named: BTreeSet<String>,
    /// The relative references that name no file, as written.
    pub missing: BTreeSet<String>,
    /// Those that name a hidden file.
    pub hidden: BTreeSet<String>,
    /// Other things the author should know (module imports, `@import`, an
    /// unclosed element).
    pub notes: BTreeSet<String>,
}

struct Page<'a> {
    read: Read<'a>,
    /// The page's folder.
    dir: &'a str,
    /// The bytes it may still inline; `None` once a file did not fit.
    room: Option<u64>,
    folded: Folded,
}

/// The folder part of a `/`-separated path (`""` at the top).
fn parent(p: &str) -> &str {
    p.rsplit_once('/').map_or("", |(d, _)| d)
}

/// A relative reference made from `from_dir`, as a path from the top: `None`
/// when it is absolute or climbs out.
fn join(from_dir: &str, reference: &str) -> Option<String> {
    if reference.starts_with('/') || reference.contains('\\') || reference.contains(':') {
        return None;
    }
    let mut parts: Vec<&str> = from_dir.split('/').filter(|s| !s.is_empty()).collect();
    for seg in reference.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    Some(parts.join("/"))
}

/// The path of a relative reference, as written, without its query and
/// fragment; `None` for an anchor and an address with a scheme or a host.
fn relative(reference: &str) -> Option<&str> {
    let path = reference.trim().split(['?', '#']).next()?;
    let scheme = path.split('/').next().is_some_and(|s| s.contains(':'));
    (!path.is_empty() && !path.starts_with("//") && !scheme).then_some(path)
}

impl Page<'_> {
    /// The path and bytes of a relative reference made from a file in
    /// `from_dir`; `None` for any other, and for one whose file is not read,
    /// which is recorded.
    fn read(&mut self, from_dir: &str, reference: &str) -> Option<(String, Vec<u8>)> {
        let path = relative(reference)?;
        let room = self.room?;
        let found = join(from_dir, &percent_decode(path))
            .ok_or(NotRead::Missing)
            .and_then(|path| Ok(((self.read)(&path, room + 1)?, path)));
        let (bytes, path) = match found {
            Ok(file) => file,
            Err(why) => {
                let list = match why {
                    NotRead::Missing => &mut self.folded.missing,
                    NotRead::Hidden => &mut self.folded.hidden,
                };
                list.insert(reference.trim().to_string());
                return None;
            }
        };
        self.folded.named.insert(path.clone());
        self.room = room.checked_sub(bytes.len() as u64);
        self.room.map(|_| (path, bytes))
    }

    /// A relative reference to a file as a data URL, with its fragment.
    fn as_data_url(&mut self, from_dir: &str, reference: &str) -> Option<String> {
        let (path, bytes) = self.read(from_dir, reference)?;
        let url = data_url(mime_for(&path), &bytes);
        Some(match reference.trim().split_once('#') {
            Some((_, fragment)) => format!("{url}#{}", fragment.replace('"', "%22")),
            None => url,
        })
    }

    /// `url(...)` references in css, rewritten to data URLs relative to the
    /// css file's own folder.
    fn css(&mut self, css: &str, css_dir: &str) -> String {
        let out = patterns::CSS_URL.replace_all(css, |c: &Captures| {
            let r = c
                .get(1)
                .or_else(|| c.get(2))
                .or_else(|| c.get(3))
                .map_or("", |m| m.as_str());
            match self.as_data_url(css_dir, r) {
                Some(d) => format!("url(\"{d}\")"),
                None => c[0].to_string(),
            }
        });
        if patterns::CSS_IMPORT
            .captures_iter(css)
            .any(|c| relative(&c[1]).is_some())
        {
            self.folded
                .notes
                .insert("a stylesheet uses @import, which is not folded".to_string());
        }
        out.into_owned()
    }

    /// A `<style>` of css from a file in `css_dir`.
    fn style(&mut self, attrs: &str, css: &str, css_dir: &str) -> String {
        let css = self.css(css, css_dir);
        format!(
            "<style{attrs}>{}</style>",
            escape_raw(&css, &patterns::STYLE_CLOSE)
        )
    }

    /// A stretch of the page between its scripts, styles and comments, with
    /// its media and links inlined.
    fn markup(&mut self, html: &str) -> String {
        // Media elements: src and poster.
        let html = patterns::MEDIA_TAG.replace_all(html, |c: &Captures| {
            let written = format!(" {}", c[2].trim().trim_end_matches('/'));
            let mut kept = written.clone();
            let mut inlined = String::new();
            for name in ["src", "poster"] {
                if let Some(v) = attr_value(&written, name)
                    && let Some(d) = self.as_data_url(self.dir, &v)
                {
                    kept = without_attr(&kept, name);
                    inlined.push_str(&format!(" {name}=\"{d}\""));
                }
            }
            let srcset = attr_value(&written, "srcset").unwrap_or_default();
            if patterns::SRCSET_URL
                .captures_iter(&srcset)
                .any(|u| relative(&u[1]).is_some())
            {
                kept = without_attr(&kept, "srcset");
                self.folded.notes.insert(
                    "an image's srcset names files, which is not folded: its src shows".to_string(),
                );
            }
            if kept == written {
                return c[0].to_string();
            }
            format!("<{}{kept}{inlined}>", &c[1])
        });
        // <link rel=stylesheet href=...> and other local link targets. Last,
        // as no markup is searched for in a stylesheet's text.
        patterns::LINK_TAG
            .replace_all(&html, |c: &Captures| {
                self.link(&c[1]).unwrap_or_else(|| c[0].to_string())
            })
            .into_owned()
    }

    /// A `<link>` whose target is a file: a stylesheet as a `<style>`, any
    /// other as a data URL.
    fn link(&mut self, attrs: &str) -> Option<String> {
        let attrs = format!(" {}", attrs.trim().trim_end_matches('/'));
        let href = attr_value(&attrs, "href")?;
        let rel = attr_value(&attrs, "rel")
            .unwrap_or_default()
            .to_ascii_lowercase();
        if rel.split_whitespace().any(|r| r == "stylesheet") {
            let (path, bytes) = self.read(self.dir, &href)?;
            // A byte order mark in a `<style>` is part of the first selector.
            let css = String::from_utf8_lossy(&bytes);
            let css = css.trim_start_matches('\u{feff}');
            let media = attr_value(&attrs, "media")
                .map(|m| format!(" media=\"{}\"", attr(&m)))
                .unwrap_or_default();
            return Some(self.style(&media, css, parent(&path)));
        }
        let url = self.as_data_url(self.dir, &href)?;
        Some(format!(
            "<link{} href=\"{url}\">",
            without_attr(&attrs, "href")
        ))
    }

    /// A `<script src>` whose source is a file, with its text inline.
    fn script(&mut self, attrs: &str) -> Option<String> {
        let src = attr_value(attrs, "src")?;
        let (_, bytes) = self.read(self.dir, &src)?;
        let kept = ["src", "integrity", "crossorigin"]
            .iter()
            .fold(attrs.to_string(), |attrs, name| without_attr(&attrs, name));
        let is_module = attr_value(attrs, "type").is_some_and(|t| t.eq_ignore_ascii_case("module"));
        // `defer` works only on a script with an address.
        if !is_module && attr_value(attrs, "defer").is_some() {
            let url = data_url("text/javascript", &bytes);
            return Some(format!("<script{kept} src=\"{url}\"></script>"));
        }
        let body = String::from_utf8_lossy(&bytes);
        if is_module && patterns::JS_FILE_IMPORT.is_match(&body) {
            self.folded.notes.insert(format!(
                "module script {src} imports other files: bundle it to one classic script, or it will not run"
            ));
        }
        let mut body = escape_raw(&body, &patterns::SCRIPT_CLOSE);
        // After a `<!--` and a `<script` in its text, a script would not end
        // at its own closing tag. Without the second, a `<!--` stays: old
        // scripts start with a line of it, which is a comment.
        if body.to_ascii_lowercase().contains("<script") {
            body = body.replace("<!--", "\\x3c!--");
        }
        Some(format!("<script{kept}>{body}</script>"))
    }
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(v) = s
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Content that sits inside `<script>` or `<style>` must not close it:
/// `closing` matches the start of that element's closing tag.
fn escape_raw(s: &str, closing: &Regex) -> String {
    closing.replace_all(s, "<\\/$1").into_owned()
}

/// Attribute `name` of a tag's attributes, as [`patterns::ATTR`] matches it.
fn attribute<'a>(attrs: &'a str, name: &str) -> Option<Captures<'a>> {
    patterns::ATTR
        .captures_iter(attrs)
        .find(|c| c[1].eq_ignore_ascii_case(name))
}

/// The value of attribute `name`, empty when it is written without one.
fn attr_value(attrs: &str, name: &str) -> Option<String> {
    let c = attribute(attrs, name)?;
    let value = c.get(2).or_else(|| c.get(3)).or_else(|| c.get(4));
    Some(value.map_or("", |m| m.as_str()).to_string())
}

/// `attrs` without attribute `name`, a space in its place: the next one may
/// follow it with none (`src="p.png"id="i"`).
fn without_attr(attrs: &str, name: &str) -> String {
    match attribute(attrs, name).map(|c| c.get_match().range()) {
        Some(at) => {
            let (before, after) = (attrs[..at.start].trim_end(), attrs[at.end..].trim_start());
            format!("{before} {after}").trim_end().to_string()
        }
        None => attrs.to_string(),
    }
}

/// The page of a widget's folder.
pub const ENTRY: &str = "index.html";

/// The page at `entry` with every file it names by a relative reference
/// inlined, each read through `read` as it is named. No text of a script is
/// searched, the author's or a library's. Fails when the page and its files,
/// each counted as often as it is named, are larger than [`MAX_BYTES`].
pub fn inline(entry: &str, read: Read) -> Result<Folded, String> {
    let page = read(entry, MAX_BYTES + 1).map_err(|_| format!("there is no {entry}"))?;
    let room = MAX_BYTES.checked_sub(page.len() as u64);
    let page = String::from_utf8(page).map_err(|_| format!("{entry} is not UTF-8"))?;
    // A browser drops a byte order mark that starts a page; behind the
    // document's own first lines it would be text.
    let page = page.strip_prefix('\u{feff}').unwrap_or(&page);
    let mut f = Page {
        read,
        dir: parent(entry),
        room,
        folded: Folded::default(),
    };
    f.folded.named.insert(entry.to_string());
    let mut html = String::with_capacity(page.len());
    let mut at = 0;
    for c in patterns::RAW_TEXT.captures_iter(page) {
        let whole = c.get_match();
        html.push_str(&f.markup(&page[at..whole.start()]));
        let folded = match (c.get(1), c.get(2)) {
            (Some(attrs), _) => f.script(attrs.as_str()),
            (_, Some(attrs)) => Some(f.style(attrs.as_str(), &c[3], f.dir)),
            _ => None,
        };
        for (unclosed, tag) in [(4, "<style>"), (5, "<script>"), (6, "<!--")] {
            if c.get(unclosed).is_some() {
                f.folded.notes.insert(format!(
                    "a {tag} that is not closed runs to the end of the page, and no file named after it is carried: close it, or write &lt; for its < if it is text"
                ));
            }
        }
        html.push_str(folded.as_deref().unwrap_or(whole.as_str()));
        at = whole.end();
    }
    html.push_str(&f.markup(&page[at..]));
    if f.room.is_none() {
        return Err(format!(
            "{entry} and the files it names are larger than {} MiB",
            MAX_BYTES / (1024 * 1024)
        ));
    }
    f.folded.html = html;
    Ok(f.folded)
}

#[cfg(test)]
mod tests;
