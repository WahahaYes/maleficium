//! PNGs from pdf figures through hayro.

const DPI: f32 = 150.0;
/// The longest a side of the picture gets.
const MAX_PX: f32 = 2400.0;

/// PNG of the first page of a standalone pdf, as a figure: the whole page at
/// [`DPI`], scaled down so neither side exceeds [`MAX_PX`]. No byte cap: the
/// caller enforces its own size limits.
pub fn pdf_first_page_png(bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    let pdf =
        hayro::hayro_syntax::Pdf::new(bytes).map_err(|e| format!("not a readable pdf: {e:?}"))?;
    let pages = pdf.pages();
    let page = pages.first().ok_or("the pdf has no pages")?;
    let (w, h) = page.render_dimensions();
    if !(w >= 1.0 && h >= 1.0) {
        return Err("the pdf page has no area".to_string());
    }
    let scale = (DPI / 72.0).min(MAX_PX / w.max(h));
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
