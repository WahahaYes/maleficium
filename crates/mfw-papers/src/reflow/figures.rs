//! Figures in the converted article, made self-contained.
//!
//! latexml's own graphics conversion is off (we ship no ImageMagick, MuPDF or
//! Ghostscript), so the converter hands over `<img class="ltx_graphics">`
//! elements. [`embed`] turns each into a file of the page's folder or inline
//! data:
//!
//! - raster files become `figures/<content hash>.<ext>`, one file for the same
//!   content;
//! - SVG files are inlined: one opened at its own address would run its scripts
//!   as the site that hosts the folder;
//! - a PDF figure is rasterized (first page, 150 dpi, 2400 px longest side);
//! - EPS, other formats, missing files and remote references become a visible
//!   placeholder plus a typed warning.
//!
//! Input contract. The converter must record the path exactly as written in
//! `\includegraphics{...}` in a `data-graphic` attribute on the `<img>`.
//! Today latexml's HTML does not: it emits `src=""` with
//! `ltx_missing ltx_missing_image` and drops the path, the options and the
//! graphicspath. An `ltx_graphics` image with no `data-graphic` therefore becomes a placeholder with a
//! [`FigureReason::NoSource`] warning, never a silent hole.
//!
//! A path is taken from the main file's folder, as TeX takes it, so it may be
//! absolute or lead out of the project. Nothing is ever fetched. File names the
//! output uses are made here from a content hash, never from the author's text.
//! The format is decided by the file's magic bytes, not its name.

use base64::Engine;
use mfw_project::guard;
use mfw_structure::patterns;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FigureReason {
    /// The converter recorded no path for this image (`data-graphic` absent).
    NoSource,
    /// An `http:` or `https:` URL; never fetched.
    Remote,
    /// No file matched, even after trying the usual extensions.
    Missing,
    /// EPS cannot be shown (no Ghostscript); convert it to PDF or PNG.
    Eps,
    /// A format we do not embed, or content that is not an image.
    Unsupported(String),
    /// Reading, rendering or writing failed.
    Failed(String),
}

impl FigureReason {
    pub(crate) fn describe(&self) -> String {
        match self {
            FigureReason::NoSource => "the converter recorded no file name".into(),
            FigureReason::Remote => "remote images are not loaded".into(),
            FigureReason::Missing => "file not found".into(),
            FigureReason::Eps => "EPS is not supported, use PDF or PNG".into(),
            FigureReason::Unsupported(what) => format!("unsupported format: {what}"),
            FigureReason::Failed(why) => why.clone(),
        }
    }
}

/// A figure that could not be embedded; its place in the article holds a
/// placeholder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FigureWarning {
    /// The reference as the document wrote it (empty for `NoSource`).
    pub file: String,
    pub reason: FigureReason,
}

pub struct Embedded {
    pub html: String,
    pub warnings: Vec<FigureWarning>,
    /// Embeds more files the same way.
    pub figures: Figures,
}

/// Rewrites every `ltx_graphics` image of `html`, whose paths start from
/// `main_dir`, the main file's folder. `graphics_paths` are the `\graphicspath`
/// directories, relative to it, in the order LaTeX searches them after it. Fails
/// when that folder is not a usable directory; a bad figure is a warning. Run it
/// once: a rewritten image has no `data-graphic` left.
pub(crate) fn embed(
    html: &str,
    main_dir: &Path,
    graphics_paths: &[String],
) -> Result<Embedded, String> {
    let mut warnings = Vec::new();
    let mut figures = Figures {
        main_dir: guard::canonical_root(&main_dir.to_string_lossy())?,
        graphics_paths: graphics_paths.to_vec(),
        files: BTreeMap::new(),
        read: HashMap::new(),
    };

    let mut out = String::with_capacity(html.len());
    let mut last = 0;
    for m in patterns::IMG_TAG.find_iter(html) {
        let attrs = parse_attrs(m.as_str());
        let is_figure = attrs
            .iter()
            .any(|(k, v)| k == "class" && v.split_whitespace().any(|c| c == "ltx_graphics"));
        if !is_figure {
            continue;
        }
        out.push_str(&html[last..m.start()]);
        last = m.end();
        let graphic = attrs
            .iter()
            .find(|(k, _)| k == "data-graphic")
            .map(|(_, v)| unescape(v));
        let replacement = match &graphic {
            None => Err(FigureReason::NoSource),
            Some(g) => figures.figure(g),
        };
        match replacement {
            Ok(src) => out.push_str(&image_tag(&attrs, &src)),
            Err(reason) => {
                let file = graphic.unwrap_or_default();
                out.push_str(&placeholder(&attrs, &file, &reason));
                warnings.push(FigureWarning { file, reason });
            }
        }
    }
    out.push_str(&html[last..]);
    Ok(Embedded {
        html: out,
        warnings,
        figures,
    })
}

/// The figure files embedded so far.
pub struct Figures {
    main_dir: PathBuf,
    graphics_paths: Vec<String>,
    /// What the page's folder holds of them, by address in it.
    pub(crate) files: BTreeMap<String, Vec<u8>>,
    /// The `src` of each file read, by canonical path, so a figure used twice is
    /// read and rendered once.
    pub(crate) read: HashMap<PathBuf, Result<String, FigureReason>>,
}

impl Figures {
    /// The `src` of the file `graphic` names, as `\includegraphics` would
    /// find it.
    pub(crate) fn figure(&mut self, graphic: &str) -> Result<String, FigureReason> {
        let path = self.resolve(graphic)?;
        if let Some(src) = self.read.get(&path) {
            return src.clone();
        }
        let src = self.build(&path);
        self.read.insert(path, src.clone());
        src
    }

    /// The file `graphic` names, the way LaTeX looks for it: the main file's
    /// folder first, then each graphicspath entry; as written, then with the
    /// usual extensions.
    fn resolve(&self, graphic: &str) -> Result<PathBuf, FigureReason> {
        let scheme = graphic.split_once("://").map(|(s, _)| s);
        if scheme.is_some_and(|s| s.eq_ignore_ascii_case("http") || s.eq_ignore_ascii_case("https"))
        {
            return Err(FigureReason::Remote);
        }
        let names = candidate_names(graphic);
        std::iter::once("")
            .chain(self.graphics_paths.iter().map(String::as_str))
            .flat_map(|dir| names.iter().map(move |n| self.main_dir.join(dir).join(n)))
            .find(|file| file.is_file())
            .map(|file| guard::resolved(&file))
            .ok_or(FigureReason::Missing)
    }

    fn build(&mut self, path: &Path) -> Result<String, FigureReason> {
        let bytes = std::fs::read(path)
            .map_err(|e| FigureReason::Failed(format!("cannot read the file: {e}")))?;
        let (bytes, ext) = match sniff(&bytes) {
            Kind::Raster(ext) => (bytes, ext),
            Kind::Svg => {
                let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
                return Ok(format!("data:image/svg+xml;base64,{data}"));
            }
            Kind::Pdf => {
                let png = crate::raster::pdf_first_page_png(bytes).map_err(FigureReason::Failed)?;
                (png, "png")
            }
            Kind::Eps => return Err(FigureReason::Eps),
            Kind::Other => {
                let ext = path
                    .extension()
                    .map(|e| e.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                return Err(FigureReason::Unsupported(if ext.is_empty() {
                    "unrecognized content".into()
                } else {
                    format!("{ext}, unrecognized content")
                }));
            }
        };
        let hash = hex(&Sha256::digest(&bytes));
        let address = format!("figures/{}.{ext}", &hash[..24]);
        self.files.insert(address.clone(), bytes);
        Ok(address)
    }
}

const EXTENSIONS: [&str; 8] = ["pdf", "png", "jpg", "jpeg", "gif", "webp", "svg", "eps"];

/// The file names to try for a reference: itself, then with each extension
/// appended (a bare `fig` and `fig.v2` both work), lower and upper case.
fn candidate_names(graphic: &str) -> Vec<String> {
    let mut v = vec![graphic.to_string()];
    for e in EXTENSIONS {
        v.push(format!("{graphic}.{e}"));
    }
    for e in EXTENSIONS {
        v.push(format!("{graphic}.{}", e.to_ascii_uppercase()));
    }
    v
}

enum Kind {
    /// The extension of its file in `figures/`.
    Raster(&'static str),
    Svg,
    Pdf,
    Eps,
    Other,
}

/// The format by magic bytes. A name can lie; the content decides.
fn sniff(b: &[u8]) -> Kind {
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        Kind::Raster("png")
    } else if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Kind::Raster("jpg")
    } else if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
        Kind::Raster("gif")
    } else if b.len() >= 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        Kind::Raster("webp")
    } else if b.starts_with(b"%PDF-") {
        Kind::Pdf
    } else if b.starts_with(b"%!PS") || b.starts_with(&[0xC5, 0xD0, 0xD3, 0xC6]) {
        Kind::Eps
    } else if looks_like_svg(b) {
        Kind::Svg
    } else {
        Kind::Other
    }
}

fn looks_like_svg(b: &[u8]) -> bool {
    let head = &b[..b.len().min(4096)];
    let Ok(text) =
        std::str::from_utf8(head).or_else(|e| std::str::from_utf8(&head[..e.valid_up_to()]))
    else {
        return false;
    };
    text.trim_start_matches('\u{feff}').contains("<svg")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Attribute name/raw value pairs of one tag, in order. Names are lowercased;
/// values stay as written (entity-escaped).
fn parse_attrs(tag: &str) -> Vec<(String, String)> {
    let inner = tag.trim_start_matches("<img");
    patterns::QUOTED_ATTR
        .captures_iter(inner)
        .map(|c| {
            (
                c[1].to_ascii_lowercase(),
                c.get(2)
                    .or_else(|| c.get(3))
                    .map_or("", |m| m.as_str())
                    .to_string(),
            )
        })
        .collect()
}

fn unescape(v: &str) -> String {
    v.replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn escape(v: &str) -> String {
    v.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The `<img>` with its real `src`, without the bookkeeping attributes and
/// the "missing" classes the converter put on it.
fn image_tag(attrs: &[(String, String)], src: &str) -> String {
    let mut tag = String::from("<img");
    let mut wrote_src = false;
    for (k, v) in attrs {
        match k.as_str() {
            "data-graphic" => {}
            "src" => {
                if !wrote_src {
                    tag.push_str(&format!(" src=\"{src}\""));
                    wrote_src = true;
                }
            }
            "class" => {
                let kept: Vec<&str> = v
                    .split_whitespace()
                    .filter(|c| *c != "ltx_missing" && *c != "ltx_missing_image")
                    .collect();
                tag.push_str(&format!(" class=\"{}\"", kept.join(" ")));
            }
            _ => tag.push_str(&format!(" {k}=\"{v}\"")),
        }
    }
    if !wrote_src {
        tag.push_str(&format!(" src=\"{src}\""));
    }
    tag.push('>');
    tag
}

/// A visible stand-in with the image's id. A page is public, so it shows the
/// file's name and not its path.
fn placeholder(attrs: &[(String, String)], file: &str, reason: &FigureReason) -> String {
    let id = attrs
        .iter()
        .find(|(k, _)| k == "id")
        .map(|(_, v)| format!(" id=\"{v}\""))
        .unwrap_or_default();
    let name = file
        .rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or("a figure");
    let label = escape(&format!("Figure not shown: {name} ({})", reason.describe()));
    format!(
        "<span{id} class=\"ltx_missing_figure\" role=\"img\" aria-label=\"{label}\">[{label}]</span>"
    )
}
