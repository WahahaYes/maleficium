//! The picture files of a page. A path starts from the main file's folder, as
//! in TeX, so it may lead out of the project. Nothing is fetched. A file's name
//! on the page is a hash of what it holds, never the author's text, and its
//! first bytes say what it is. A PDF is shown as a picture of its first page.

use base64::Engine;
use mfw_project::guard;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

/// The first bytes of the pictures that a browser shows, and their extension.
const PICTURES: [(&[u8], &str); 4] = [
    (b"\x89PNG", "png"),
    (b"\xFF\xD8\xFF", "jpg"),
    (b"GIF8", "gif"),
    (b"RIFF", "webp"),
];
/// The extensions a name may leave out, also in upper case.
const EXTENSIONS: [&str; 8] = ["pdf", "png", "jpg", "jpeg", "gif", "webp", "svg", "eps"];

pub struct Figures<'a> {
    pub main_dir: &'a Path,
    /// The `\graphicspath` folders, from the main file's.
    pub paths: &'a [String],
    /// The page's files, by address.
    pub files: BTreeMap<String, Vec<u8>>,
    /// The `src` of each file read, or why there is none, by canonical path.
    pub read: HashMap<PathBuf, Result<String, String>>,
}

impl Figures<'_> {
    /// The `src` of the file that `\includegraphics{<name>}` finds.
    pub fn src(&mut self, name: &str) -> Result<String, String> {
        let endings = EXTENSIONS.map(|e| [format!(".{e}"), format!(".{}", e.to_uppercase())]);
        let path = std::iter::once("")
            .chain(self.paths.iter().map(String::as_str))
            .map(|dir| self.main_dir.join(dir))
            .flat_map(|dir| {
                let with = |end: &String| dir.join(format!("{name}{end}"));
                let mut names = vec![dir.join(name)];
                names.extend(endings.iter().flatten().map(with));
                names
            })
            .find(|file| file.is_file())
            .ok_or("file not found")?;
        let path = guard::resolved(&path);
        if !self.read.contains_key(&path) {
            let src = self.add(&path);
            self.read.insert(path.clone(), src);
        }
        self.read[&path].clone()
    }

    fn add(&mut self, path: &Path) -> Result<String, String> {
        let mut bytes = std::fs::read(path).map_err(|e| format!("cannot read the file: {e}"))?;
        let known = |(start, ext): &(&[u8], &'static str)| {
            let is_webp = bytes.get(8..12) == Some(b"WEBP");
            (bytes.starts_with(start) && (*ext != "webp" || is_webp)).then_some(*ext)
        };
        let ext = if let Some(ext) = PICTURES.iter().find_map(known) {
            ext
        } else if bytes.starts_with(b"%PDF-") {
            bytes = first_page(bytes)?;
            "png"
        } else if String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]).contains("<svg") {
            // Inline: at an address of its own its scripts would run as the site.
            let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
            return Ok(format!("data:image/svg+xml;base64,{data}"));
        } else {
            return Err("it is not a PDF, PNG, JPEG, GIF, WebP or SVG picture".to_string());
        };
        let hash = Sha256::digest(&bytes);
        let name: String = hash[..12].iter().map(|b| format!("{b:02x}")).collect();
        let address = format!("figures/{name}.{ext}");
        self.files.insert(address.clone(), bytes);
        Ok(address)
    }
}

/// A PNG of a PDF's first page, at 150 dpi and at most 2400 px a side.
fn first_page(pdf: Vec<u8>) -> Result<Vec<u8>, String> {
    let pdf =
        hayro::hayro_syntax::Pdf::new(pdf).map_err(|e| format!("not a readable pdf: {e:?}"))?;
    let page = pdf.pages().first().ok_or("the pdf has no pages")?;
    let (w, h) = page.render_dimensions();
    if !(w >= 1.0 && h >= 1.0) {
        return Err("the pdf page has no area".to_string());
    }
    let scale = (150.0 / 72.0_f32).min(2400.0 / w.max(h));
    let pixmap = hayro::PixmapSettings {
        x_scale: scale,
        y_scale: scale,
        bg_color: hayro::vello_cpu::color::palette::css::WHITE,
    };
    hayro::render(
        page,
        &hayro::RenderCache::new(),
        &hayro::hayro_interpret::InterpreterSettings::default(),
        &hayro::RenderSettings::default(),
        &pixmap,
    )
    .into_png()
    .map_err(|e| format!("cannot encode the pdf page: {e}"))
}
