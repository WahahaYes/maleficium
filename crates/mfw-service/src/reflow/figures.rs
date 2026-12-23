//! Figures in the converted article, made self-contained.
//!
//! latexml's own graphics conversion is off (we ship no ImageMagick, MuPDF or
//! Ghostscript), so the converter hands over `<img class="ltx_graphics">`
//! elements. [`embed`] turns each into a file or inline data:
//!
//! - raster files are inlined as `data:` URIs (single-file) or copied to
//!   `figures/<content hash>.<ext>` (folder, deduplicated);
//! - SVG files are inlined in both: one opened at its own address would run
//!   its scripts as the site that hosts the folder;
//! - a PDF figure is rasterized (first page, 150 dpi, 2400 px longest side);
//! - EPS, other formats, missing files and remote references become a visible
//!   placeholder plus a typed warning.
//!
//! Input contract. The converter must record the path exactly as written in
//! `\includegraphics{...}` in a `data-graphic` attribute on the `<img>`.
//! Today latexml's HTML does not: it emits `src=""` with
//! `ltx_missing ltx_missing_image` and drops the path, the options and the
//! graphicspath (see `fixtures/figures-probe.frag`). An `ltx_graphics` image
//! with no `data-graphic` therefore becomes a placeholder with a
//! [`FigureReason::NoSource`] warning, never a silent hole. Whatever `src` it
//! carried is discarded too, so no author-supplied URL survives.
//!
//! A path is taken from the main file's folder, as TeX takes it, so it may be
//! absolute or lead out of the project. Nothing is ever fetched. File names the
//! output uses are made here from a content hash, never from the author's text.
//! The format is decided by the file's magic bytes, not its name.

use crate::guard;
use base64::Engine;
use maleficium_structure::patterns;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// PDF figures render at this resolution, capped to [`PDF_MAX_PX`] a side.
pub const PDF_DPI: f32 = 150.0;
pub const PDF_MAX_PX: u32 = 2400;

/// Where the figures go.
#[derive(Debug, Clone)]
pub enum Mode {
    /// Inline every figure as a `data:` URI.
    SingleFile,
    /// Write figures into `<dir>/figures/` and reference them as
    /// `figures/<hash>.<ext>`, but for SVG, inlined as above. `dir` is the bundle folder, chosen by the app.
    Folder { dir: PathBuf },
}

#[derive(Debug, Clone, Default)]
pub struct Options {
    /// `\graphicspath` directories, relative to the main file's folder, in
    /// the order LaTeX searches them after that folder.
    pub graphics_paths: Vec<String>,
}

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
/// `main_dir`, the main file's folder. Fails only when that is not a usable
/// directory or the folder mode cannot create `figures/`; a bad figure is a warning, not an error. Run it once on
/// converter output (an already rewritten article has no `data-graphic` left
/// and would turn into placeholders).
pub fn embed(html: &str, main_dir: &Path, mode: &Mode, opts: &Options) -> Result<Embedded, String> {
    let main_dir = guard::canonical_root(&main_dir.to_string_lossy())?;
    let mut warnings = Vec::new();
    let figures_dir = match mode {
        Mode::Folder { dir } => {
            let d = dir.join("figures");
            std::fs::create_dir_all(&d)
                .map_err(|e| format!("cannot create {}: {e}", d.display()))?;
            Some(d)
        }
        Mode::SingleFile => None,
    };
    let mut figures = Figures {
        main_dir,
        graphics_paths: opts.graphics_paths.clone(),
        figures_dir,
        cache: HashMap::new(),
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

#[derive(Clone)]
struct Embedding {
    /// `figures/<hash>.<ext>` for a raster in folder mode, else the data URI.
    src: String,
}

/// The figure files embedded so far.
pub struct Figures {
    main_dir: PathBuf,
    graphics_paths: Vec<String>,
    figures_dir: Option<PathBuf>,
    /// By canonical source path, so a figure used twice is read and
    /// rendered once.
    cache: HashMap<PathBuf, Result<std::rc::Rc<Embedding>, FigureReason>>,
}

impl Figures {
    /// Every file read, by its canonical path.
    pub fn into_files(self) -> impl Iterator<Item = PathBuf> {
        self.cache.into_keys()
    }

    /// The `src` of the file `graphic` names, as `\includegraphics` would
    /// find it.
    pub fn figure(&mut self, graphic: &str) -> Result<String, FigureReason> {
        let path = self.resolve(graphic)?;
        let emb = match self.cache.get(&path) {
            Some(r) => r.clone(),
            None => {
                let r = self.build(&path).map(std::rc::Rc::new);
                self.cache.insert(path.clone(), r.clone());
                r
            }
        }?;
        Ok(emb.src.clone())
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

    fn build(&self, path: &Path) -> Result<Embedding, FigureReason> {
        let bytes = std::fs::read(path)
            .map_err(|e| FigureReason::Failed(format!("cannot read the file: {e}")))?;
        let (bytes, kind) = match sniff(&bytes) {
            Kind::Raster(k) => (bytes, k),
            Kind::Pdf => {
                let png = crate::raster::pdf_first_page_png(bytes, PDF_DPI, PDF_MAX_PX)
                    .map_err(FigureReason::Failed)?;
                (png, RasterKind::Png)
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
        let src = match (&self.figures_dir, kind.file_ext()) {
            (Some(dir), Some(ext)) => {
                let hash = hex(&Sha256::digest(&bytes));
                let name = format!("{}.{ext}", &hash[..24]);
                let target = dir.join(&name);
                if !target.exists() {
                    let tmp = dir.join(format!("{name}.part"));
                    std::fs::write(&tmp, &bytes)
                        .and_then(|_| std::fs::rename(&tmp, &target))
                        .map_err(|e| FigureReason::Failed(format!("cannot write {name}: {e}")))?;
                }
                format!("figures/{name}")
            }
            _ => format!(
                "data:{};base64,{}",
                kind.mime(),
                base64::engine::general_purpose::STANDARD.encode(&bytes)
            ),
        };
        Ok(Embedding { src })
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

#[derive(Clone, Copy)]
enum RasterKind {
    Png,
    Jpeg,
    Gif,
    Webp,
    Svg,
}

impl RasterKind {
    fn mime(self) -> &'static str {
        match self {
            RasterKind::Png => "image/png",
            RasterKind::Jpeg => "image/jpeg",
            RasterKind::Gif => "image/gif",
            RasterKind::Webp => "image/webp",
            RasterKind::Svg => "image/svg+xml",
        }
    }
    /// The extension of its file in `figures/`; an SVG gets none.
    fn file_ext(self) -> Option<&'static str> {
        match self {
            RasterKind::Png => Some("png"),
            RasterKind::Jpeg => Some("jpg"),
            RasterKind::Gif => Some("gif"),
            RasterKind::Webp => Some("webp"),
            RasterKind::Svg => None,
        }
    }
}

enum Kind {
    Raster(RasterKind),
    Pdf,
    Eps,
    Other,
}

/// The format by magic bytes. A name can lie; the content decides.
fn sniff(b: &[u8]) -> Kind {
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        Kind::Raster(RasterKind::Png)
    } else if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Kind::Raster(RasterKind::Jpeg)
    } else if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
        Kind::Raster(RasterKind::Gif)
    } else if b.len() >= 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        Kind::Raster(RasterKind::Webp)
    } else if b.starts_with(b"%PDF-") {
        Kind::Pdf
    } else if b.starts_with(b"%!PS") || b.starts_with(&[0xC5, 0xD0, 0xD3, 0xC6]) {
        Kind::Eps
    } else if looks_like_svg(b) {
        Kind::Raster(RasterKind::Svg)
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

#[cfg(test)]
mod tests;
