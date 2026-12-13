//! PNGs from pdf pages through hayro: a standalone figure's first page and
//! a widget's crop of the pdf of record.

use crate::widgets::WidgetRect;

/// PNG of the first page of a standalone pdf, as a figure: the whole page at
/// `dpi`, scaled down so neither side exceeds `max_px`. No byte cap: the
/// caller enforces its own size limits.
pub fn pdf_first_page_png(bytes: Vec<u8>, dpi: f32, max_px: u32) -> Result<Vec<u8>, String> {
    use hayro::vello_cpu::color::palette::css::WHITE;

    let pdf =
        hayro::hayro_syntax::Pdf::new(bytes).map_err(|e| format!("not a readable pdf: {e:?}"))?;
    let pages = pdf.pages();
    let page = pages.first().ok_or("the pdf has no pages")?;
    let (w, h) = page.render_dimensions();
    if !(w >= 1.0 && h >= 1.0) {
        return Err("the pdf page has no area".to_string());
    }
    let scale = (dpi / 72.0).min(max_px as f32 / w.max(h));
    let pixmap = hayro::PixmapSettings {
        x_scale: scale,
        y_scale: scale,
        bg_color: WHITE,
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

/// The rendered region of a page, as a PNG: what a table's typeset rows look
/// like in the pdf of record.
pub(crate) fn crop_png(
    pdf: &hayro::hayro_syntax::Pdf,
    page: u32,
    r: &WidgetRect,
) -> Result<Vec<u8>, String> {
    use hayro::vello_cpu::Pixmap;
    use hayro::vello_cpu::color::palette::css::WHITE;
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let p = &pdf.pages()[page as usize - 1];
        let (_, page_h) = p.render_dimensions();
        // necro-allow rust/lossy-cast: f64 to f32 only rounds; hayro takes an f32 scale, and an out-of-range width is inf, scale 0, refused below
        let width_pt = ((r.x1 - r.x0) as f32).max(1.0);
        let scale = 2.0f32.min(1600.0 / width_pt);
        let pixmap = hayro::PixmapSettings {
            x_scale: scale,
            y_scale: scale,
            bg_color: WHITE,
        };
        let full = hayro::render(
            p,
            &hayro::RenderCache::new(),
            &hayro::hayro_interpret::InterpreterSettings::default(),
            &hayro::RenderSettings::default(),
            &pixmap,
        );
        let (w, h) = (full.width() as usize, full.height() as usize);
        let scale_px = f64::from(scale);
        // necro-allow rust/lossy-cast: float-to-int `as` saturates (NaN to 0) and min(hi) clamps to the pixmap
        let floor_px = |v: f64, hi: usize| ((v * scale_px).max(0.0) as usize).min(hi);
        // necro-allow rust/lossy-cast: float-to-int `as` saturates (NaN to 0) and min(hi) clamps to the pixmap
        let ceil_px = |v: f64, hi: usize| ((v * scale_px).ceil().max(0.0) as usize).min(hi);
        let page_h = f64::from(page_h);
        let (x0, x1) = (floor_px(r.x0, w), ceil_px(r.x1, w));
        let (y0, y1) = (floor_px(page_h - r.y1, h), ceil_px(page_h - r.y0, h));
        if x1 <= x0 || y1 <= y0 {
            return Err(format!("the widget's rect lies outside page {page}"));
        }
        let raw = full.data_as_u8_slice();
        let mut buf = Vec::with_capacity((x1 - x0) * (y1 - y0) * 4);
        for row in y0..y1 {
            buf.extend_from_slice(&raw[row * w * 4 + x0 * 4..row * w * 4 + x1 * 4]);
        }
        let w16 = u16::try_from(x1 - x0)
            .map_err(|_| format!("the widget crop on page {page} is too wide to encode"))?;
        let h16 = u16::try_from(y1 - y0)
            .map_err(|_| format!("the widget crop on page {page} is too tall to encode"))?;
        Pixmap::from_parts(buf, w16, h16, hayro::vello_cpu::PixelMetadata::default())
            .into_png()
            .map_err(|e| format!("cannot encode the table crop: {e}"))
    }))
    .map_err(|_| format!("the renderer failed on page {page}"))?
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A one-page pdf with a filled box, written by hand so tests need no engine.
    pub(crate) fn tiny_pdf() -> Vec<u8> {
        let content = b"0 0 1 rg 100 600 200 100 re f";
        let objs = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R >>".to_string(),
            format!(
                "<< /Length {} >>\nstream\n{}\nendstream",
                content.len(),
                std::str::from_utf8(content).unwrap()
            ),
        ];
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            offsets.push(out.len());
            out.extend(format!("{} 0 obj\n{}\nendobj\n", i + 1, o).as_bytes());
        }
        let xref = out.len();
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
        for off in offsets {
            out.extend(format!("{:010} 00000 n \n", off).as_bytes());
        }
        out.extend(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
                objs.len() + 1,
                xref
            )
            .as_bytes(),
        );
        out
    }

    fn png_size(bytes: &[u8]) -> (u32, u32) {
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
        let n = |i: usize| u32::from_be_bytes(bytes[i..i + 4].try_into().unwrap());
        (n(16), n(20))
    }

    #[test]
    fn a_figure_pdf_renders_its_first_page_within_the_pixel_cap() {
        let png = pdf_first_page_png(tiny_pdf(), 150.0, 2400).unwrap();
        // 612x792 pt at 150 dpi, give or take a rounded pixel.
        let (w, h) = png_size(&png);
        assert!(w.abs_diff(1275) <= 1 && h.abs_diff(1650) <= 1, "{w}x{h}");
        let capped = pdf_first_page_png(tiny_pdf(), 150.0, 400).unwrap();
        let (cw, ch) = png_size(&capped);
        assert!(cw.max(ch) <= 400 && ch >= 398, "{cw}x{ch}");
        assert!(pdf_first_page_png(b"not a pdf".to_vec(), 150.0, 400).is_err());
    }
}
