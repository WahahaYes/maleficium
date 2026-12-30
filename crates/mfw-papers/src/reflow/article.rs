//! The article of the page: what latexml made of the paper, parsed once, with
//! one function for each thing that a page needs otherwise. Nothing that is
//! wrong in it stops the export: each is a warning.

use super::figures::Figures;
use crate::bundle::{BundleWarning, BundleWarningKind, fold};
use crate::widgets::{Contents, Paper, Widget};
use mfw_structure::patterns;

use dom_query::{Document, Selection};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// The download link of the PDF beside the page.
const PDF_LINK: &str = "<p class=\"m-pdf-link\"><a id=\"pdf-link\" href=\"paper.pdf\" download=\"paper.pdf\">Download PDF</a></p>";

pub struct Article {
    /// The `<article>` element.
    pub html: String,
    pub warnings: Vec<BundleWarning>,
    /// How often it shows the raw LaTeX of each undefined command.
    pub undefined: BTreeMap<String, usize>,
    /// The pictures it shows as files, by address in the export.
    pub figures: BTreeMap<String, Vec<u8>>,
    /// The picture files read, by canonical path.
    pub files: Vec<PathBuf>,
}

/// The article of `html`, the conversion of a main file in `main_dir` that
/// compiled to `paper`, whose widgets name their folders in the export.
pub fn build(html: &str, main_dir: &Path, paper: &Paper) -> Result<Article, String> {
    let doc = Document::from(html);
    let found = doc.select_single("article.ltx_document");
    let Some(&article) = found.nodes().first() else {
        return Err("the converter wrote no article".to_string());
    };
    let mut figures = Figures {
        main_dir,
        paths: &paper.graphics_paths,
        files: BTreeMap::new(),
        read: HashMap::new(),
    };
    let mut warnings = Vec::new();
    show_figures(&found, &mut figures, &mut warnings);
    place_widgets(&found, &paper.widgets, &mut figures, &mut warnings);

    // The page colour is the reader theme's (`--m-paper`), not latexml's.
    page_background(&article);
    text_colour(&article);

    // The last first: a drawing moved into its paragraph takes the ones before
    // it along.
    for drawing in doc.select("article.ltx_document svg").nodes().iter().rev() {
        place_drawing(drawing);
    }

    // A proof's closing mark is amsthm's qed symbol (U+220E), which renders
    // as a solid box in fonts without the glyph: draw the box in CSS
    // instead, so the mark reads in every browser.
    for proof in doc.select("article.ltx_document .ltx_proof").nodes() {
        qed_box(proof);
    }

    let mut undefined = BTreeMap::new();
    for command in found.select(".ltx_ERROR, .undefined").iter() {
        let text = command.text();
        let name = patterns::MACRO_NAME
            .find(&text)
            .map_or(text.trim(), |m| m.as_str());
        *undefined.entry(name.to_string()).or_default() += 1;
    }

    // The title block: the title, then the authors and the date.
    let title_block = doc
        .select(
            "article.ltx_document > .ltx_title_document, \
             article.ltx_document > .ltx_authors, \
             article.ltx_document > .ltx_dates",
        )
        .last();
    let entries = contents(&article, 0);
    if entries.len() > 1 && paper.reader.contents != Contents::Off {
        let mut nav = String::from(
            "<nav class=\"m-contents\" aria-label=\"Contents\"><h2 class=\"m-contents-title\">Contents</h2>",
        );
        write_entries(&entries, &mut nav);
        nav.push_str("</nav>");
        for toc in doc.select("article.ltx_document nav.ltx_toc_toc").nodes() {
            drop_toc(toc);
        }
        let abstract_ = doc.select("article.ltx_document > .ltx_abstract").first();
        let first_section = doc.select("article.ltx_document > section").first();
        if paper.reader.contents == Contents::Top && abstract_.exists() {
            abstract_.before_html(nav);
        } else if paper.reader.contents == Contents::Top && title_block.exists() {
            title_block.after_html(nav);
        } else if abstract_.exists() {
            abstract_.after_html(nav);
        } else if first_section.exists() {
            first_section.before_html(nav);
        } else {
            article.append_html(nav);
        }
        // The stylesheet sets the list beside the text when there is room.
        if paper.reader.contents == Contents::Left {
            article.add_class("m-has-contents");
        }
    }
    keep_inert(&article);
    // Right under the title block, so before the abstract and a top list.
    if paper.reader.pdf_link {
        if title_block.exists() {
            title_block.after_html(PDF_LINK);
        } else {
            article.prepend_html(PDF_LINK);
        }
    }
    Ok(Article {
        html: article.html().to_string(),
        warnings,
        undefined,
        figures: figures.files,
        files: figures.read.into_keys().collect(),
    })
}

/// Gives each picture its file, or shows its name in its place. The page is
/// public, so nothing of it tells the file's path.
fn show_figures(article: &Selection, figures: &mut Figures, warnings: &mut Vec<BundleWarning>) {
    for img in article.select("img.ltx_graphics").nodes() {
        let file = img.attr_or("data-graphic", "a picture whose name the converter lost");
        match figures.src(&file) {
            Ok(src) => {
                img.set_attr("src", &src);
                img.remove_attr("data-graphic");
                img.remove_class("ltx_missing ltx_missing_image");
            }
            Err(why) => {
                let name = file.rsplit(['/', '\\']).next().unwrap_or_default();
                img.rename("span");
                img.retain_attrs(&["id"]);
                img.set_attr("class", "ltx_missing_figure");
                img.set_text(format!("[Figure not shown: {name} ({why})]"));
                warnings.push(BundleWarning {
                    kind: BundleWarningKind::Figure,
                    message: format!("figure {file} is not shown: {why}"),
                });
            }
        }
    }
}

/// Puts each widget where the document has it: the package's binding leaves an
/// empty `span.m-widget` for each `\interactive`, in the order of the record.
fn place_widgets(
    article: &Selection,
    widgets: &[Widget],
    figures: &mut Figures,
    warnings: &mut Vec<BundleWarning>,
) {
    let mut units = Vec::new();
    for w in widgets {
        let poster = match (&w.poster, crate::diagnostics::no_poster(w)) {
            (_, Some(why)) => Err(why),
            (file, None) => {
                let file = file.as_deref().unwrap_or_default();
                figures
                    .src(file)
                    .map_err(|why| format!("poster= {file}: {why}"))
            }
        };
        units.push(mount_unit(w, poster.as_deref().ok()));
        if let Err(why) = poster {
            warnings.push(BundleWarning {
                kind: BundleWarningKind::PlaceholderPoster,
                message: format!("widget {} shows a placeholder: {why}", w.id),
            });
        }
    }
    let places = article.select("span.m-widget");
    if places.length() == units.len() {
        for (place, unit) in places.nodes().iter().zip(units) {
            place.replace_with_html(unit);
        }
        // The caption of the float around it is the widget's.
        article
            .select("figure:has(> figcaption) figure[data-widget] > figcaption")
            .remove();
        return;
    }
    warnings.push(BundleWarning {
        kind: BundleWarningKind::WidgetJoin,
        message: format!(
            "the PDF has {} widgets and the page has places for {}, so they are all at the page's end: use a box that holds a widget (\\sbox, \\savebox) exactly once, and show every widget in the PDF and on the page alike",
            units.len(),
            places.length()
        ),
    });
    if !units.is_empty() {
        article.append_html(format!(
            "<section><h2 class=\"ltx_title\">Interactive figures</h2>{}</section>",
            units.concat()
        ));
    }
}

/// The figure that `reader.js` puts a widget into: its folder and options, and
/// its poster or a placeholder of that shape. `--ar` is the shape of the box in
/// the PDF, `--fw` the author's part of the line. Its caption is its number.
fn mount_unit(w: &Widget, poster: Option<&str>) -> String {
    let option = |key| {
        w.options
            .iter()
            .find(|o| o.key == key)
            .map(|o| o.value.as_str())
    };
    let width = option("width").and_then(|v| v.strip_suffix("pt")?.parse::<f64>().ok());
    let part = width.map_or(1.0, |pt| (pt / w.line_width).min(1.0));
    let alt = fold::attr(if w.alt.is_empty() && poster.is_none() {
        "Interactive figure"
    } else {
        &w.alt
    });
    let poster = match poster {
        Some(src) => format!("<img class=\"poster\" src=\"{src}\" alt=\"{alt}\">"),
        None => format!(
            "<div class=\"poster m-no-poster\" role=\"img\" aria-label=\"{alt}\">Interactive figure</div>"
        ),
    };
    let caption = w
        .figure
        .as_ref()
        .or(w.label.as_ref())
        .map_or(String::new(), |number| {
            format!(
                "<figcaption><strong>{}</strong></figcaption>",
                fold::text(number)
            )
        });
    format!(
        "<figure id=\"{id}\" data-widget=\"{id}\" data-folder=\"{}\" data-options=\"{}\" style=\"--ar:{:.2} / {:.2}; --fw:{part:.3}\"><div class=\"frame\">{poster}</div>{caption}</figure>",
        fold::attr(&w.folder),
        fold::attr(option("options").unwrap_or_default()),
        w.width,
        w.height,
        id = w.id,
    )
}

/// The elements of a page that neither run nor load anything by themselves, but
/// for the addresses that [`keep_inert`] checks: what latexml writes, and the rest
/// of MathML and of SVG's shapes.
const ELEMENTS: &str = "\
    article section header footer nav div span p br h1 h2 h3 h4 h5 h6 a abbr sub sup em strong \
    cite code pre del blockquote ul ol li dl dt dd figure figcaption img \
    table thead tbody tfoot tr td th \
    math semantics annotation mrow mi mo mn mtext ms mspace mstyle merror mpadded mphantom \
    mfenced menclose mfrac msqrt mroot msub msup msubsup munder mover munderover \
    mmultiscripts mprescripts none mtable mtr mlabeledtr mtd \
    svg g defs symbol use path rect circle ellipse line polyline polygon text tspan \
    foreignObject clipPath mask pattern marker linearGradient radialGradient stop";

/// Keeps what a paper may put on a page: elements that do nothing, without
/// handlers, and addresses that lead to a website, a mail address, a place in the
/// article or a figure of the export. A paper reaches past LaTeX, by a converter
/// binding or a command of latexml, and the page may be part of a website.
fn keep_inert(article: &dom_query::NodeRef) {
    let ids: HashSet<String> = article
        .descendants()
        .iter()
        .filter_map(|n| n.id_attr().map(|i| i.to_string()))
        .collect();
    for n in std::iter::once(*article).chain(article.descendants()) {
        let name = n.node_name().unwrap_or_default();
        let is_known = |known: &str| known.eq_ignore_ascii_case(&name);
        if !n.is_text() && !ELEMENTS.split_whitespace().any(is_known) {
            n.remove_from_parent();
            continue;
        }
        for attr in n.attrs() {
            let (key, value) = (&*attr.name.local, attr.value.to_ascii_lowercase());
            let starts = |start: &&str| value.starts_with(*start);
            let is_kept = match key.rsplit(':').next().unwrap_or_default() {
                "href" if ["http://", "https://", "mailto:"].iter().any(starts) => {
                    // No other element is a link, and `use` loads its address.
                    is_known("a") || name.starts_with('m')
                }
                // The text of a listing.
                "href" if starts(&"data:text/plain;base64,") => n.has_attr("download"),
                "href" => match attr.value.split_once('#') {
                    Some(("", id)) if ids.contains(id) => true,
                    // A reference to `page.html#x`, which is this page.
                    Some((_, id)) if ids.contains(id) => {
                        n.remove_attr(key);
                        n.set_attr(key, &format!("#{id}"));
                        true
                    }
                    _ => false,
                },
                "src" => ["figures/", "data:image/"].iter().any(starts),
                "background" | "ping" | "srcset" | "attributionsrc" => false,
                "alt" | "alttext" | "aria-label" | "content" | "title" => true,
                data if data.starts_with("data-") => true,
                handler if handler.starts_with("on") => false,
                // What may hold CSS, where a name may be written in escapes.
                _ => {
                    !value.contains('\\')
                        && !value.contains("image-set(")
                        && !value.replace("url(#", "").contains("url(")
                }
            };
            if !is_kept {
                n.remove_attr(key);
            }
        }
    }
}

/// Drop latexml's copies of the page colour from the math. `\pagecolor`
/// is a font background to latexml: text carries it once, as
/// `--ltx-bg-color` on the article root (which no reader rule uses), but
/// the MathML writer resolves the inherited background and restates it as
/// `mathbackground` on every token, which would paint the page's light
/// colour behind each formula on a dark reader. The reader takes the page
/// colour from the theme record instead, so a math background inherited from
/// the root goes; one set by a box inside the article (`\colorbox`) stays.
fn page_background(article: &dom_query::NodeRef) {
    let Some(page) = article
        .attr("style")
        .as_deref()
        .and_then(|s| ltx_colour(s, "--ltx-bg-color"))
    else {
        return;
    };
    for n in article.descendants() {
        let Some(bg) = n.attr("mathbackground") else {
            continue;
        };
        if !bg.eq_ignore_ascii_case(&page) {
            continue;
        }
        let boxed = n
            .ancestors(None)
            .into_iter()
            .take_while(|a| a.id != article.id)
            .any(|a| {
                a.attr("style")
                    .as_deref()
                    .and_then(|s| ltx_colour(s, "--ltx-bg-color"))
                    .is_some()
            });
        if !boxed {
            n.remove_attr("mathbackground");
        }
    }
}

/// Shows math in the colour of the paper's text as the page shows that text.
/// The colour most of the text has (a `\color` that holds for the whole paper)
/// is only a `--ltx-fg-color` there, which no reader rule uses, but on math it
/// is a `mathcolor` too, which goes. Math in any other colour keeps it, and so
/// does math on a background of its own.
fn text_colour(article: &dom_query::NodeRef) {
    let mut letters: BTreeMap<Option<String>, usize> = BTreeMap::new();
    for text in article.descendants().iter().filter(|n| n.is_text()) {
        let colour = text.ancestors(None).iter().find_map(|a| {
            a.attr("style")
                .and_then(|s| ltx_colour(&s, "--ltx-fg-color"))
        });
        *letters.entry(colour).or_default() += text.text().trim().len();
    }
    let Some((Some(most), _)) = letters.into_iter().max_by_key(|(_, n)| *n) else {
        return;
    };
    for n in article.descendants() {
        if !n.has_attr("mathbackground")
            && n.attr("mathcolor")
                .is_some_and(|c| c.eq_ignore_ascii_case(&most))
        {
            n.remove_attr("mathcolor");
        }
    }
}

/// The colour an inline style gives latexml's variable `name`.
fn ltx_colour(style: &str, name: &str) -> Option<String> {
    style.split(';').find_map(|d| {
        let (k, v) = d.split_once(':')?;
        (k.trim() == name).then(|| v.trim().to_string())
    })
}

/// Fits a TikZ drawing to the page. The colour it has where the author gave
/// none (its ink) becomes the text's, and one that starts a paragraph, or a
/// small one that starts a line set apart, joins the text, which latexml puts
/// after it. Two keep their ink: one that stands alone, marked `m-drawing` to
/// sit on the paper's colour, and one that fills a shape with a colour, on which
/// the ink may lie. In a figure's line one that is not small, or one with ink and
/// such a fill, stands alone.
fn place_drawing(drawing: &dom_query::NodeRef) {
    const PAINTS: [&str; 2] = ["fill", "stroke"];
    let ink = drawing
        .attr("color")
        .map_or_else(|| "#000000".to_string(), |c| c.to_string());
    let (mut has_ink, mut has_fill) = (false, false);
    for part in drawing.descendants() {
        for paint in PAINTS {
            if part.attr(paint).is_some_and(|colour| *colour == *ink) {
                part.set_attr(paint, "currentColor");
            }
        }
        // The page shows a label in the ink, whatever its colour.
        has_ink |= part.has_name("foreignObject");
        if !part.has_name("path") {
            continue;
        }
        let style = part.attr("style").unwrap_or_default();
        for paint in PAINTS {
            let colour = part.ancestors(None).iter().find_map(|g| g.attr(paint));
            if let Some(colour) = colour
                && !style.contains(&format!("{paint}:none"))
            {
                let inked = &*colour == "currentColor";
                has_ink |= inked;
                has_fill |= !inked && paint == "fill";
            }
        }
    }
    drawing.remove_attr("color");
    apply_scale(drawing);

    let holder = drawing.parent().filter(|p| p.has_class("ltx_inline-block"));
    let around = drawing.ancestors(None);
    let in_figure = around
        .iter()
        .find(|a| a.has_name("figure") || a.has_name("figcaption"))
        .is_some_and(|a| a.has_class("ltx_figure"));
    let below = |side: &str, max: f64| {
        let size = drawing.attr(side).and_then(|v| v.parse::<f64>().ok());
        size.is_some_and(|size| size < max)
    };
    // Less than two lines high, and as narrow.
    let is_mark =
        below("height", 40.0) && below("width", 40.0) && !(in_figure && has_ink && has_fill);
    let mut alone = in_figure && !(is_mark && in_text(&around))
        || holder.and_then(|h| h.parent()).is_some_and(|block| {
            block.has_name("figure")
                || block.has_class("ltx_para")
                || block.has_class("ltx_flex_cell")
        });
    let set_apart = in_figure || SIDES.iter().any(|(_, class)| drawing.has_class(class));
    if let Some(holder) = holder
        && alone
        && (!set_apart || is_mark)
        && let Some(text) = text_after(&holder)
    {
        alone = false;
        if !text.text().starts_with([',', '.', ':', ';', '!', '?', ')']) {
            text.prepend_html(" ");
        }
        text.prepend_child(&holder);
    }
    if alone && has_ink {
        drawing.add_class("m-drawing");
    }
    if (alone && has_ink) || has_fill {
        let style = drawing.attr("style").unwrap_or_default();
        drawing.set_attr("style", &format!("color:{ink};{style}"));
    }
}

/// Whether the paragraph or table cell a drawing is in, the nearest of `around`,
/// holds text besides drawings.
fn in_text(around: &[dom_query::NodeRef]) -> bool {
    let line = around
        .iter()
        .find(|a| a.has_class("ltx_p") || a.has_class("ltx_td"));
    line.is_some_and(|line| {
        line.descendants().iter().any(|n| {
            n.is_text()
                && !n.text().trim().is_empty()
                && !n.ancestors(None).iter().any(|a| a.has_name("svg"))
        })
    })
}

/// The paragraph right after a drawing's `holder`. In a figure latexml ends a
/// row between the two: the drawing is then taken out, and with it a cell that
/// held nothing else. One in a box beside others stays there.
fn text_after<'a>(holder: &dom_query::NodeRef<'a>) -> Option<dom_query::NodeRef<'a>> {
    let is_text = |n: &dom_query::NodeRef| n.has_class("ltx_p");
    if let Some(next) = holder.next_element_sibling() {
        return Some(next).filter(is_text);
    }
    let mut cell = holder.parent()?;
    while !cell.has_class("ltx_flex_cell") {
        if !cell.has_class("ltx_block") || cell.next_element_sibling().is_some() {
            return None;
        }
        cell = cell.parent()?;
    }
    let is_break = |n: &dom_query::NodeRef| n.has_class("ltx_flex_break");
    let starts_row = cell.prev_element_sibling().as_ref().is_none_or(is_break);
    if !starts_row && !holder.parent()?.has_class("ltx_flex_cell") {
        return None;
    }
    let row_end = cell.next_element_sibling().filter(is_break)?;
    let text = row_end
        .next_element_sibling()?
        .first_element_child()
        .filter(is_text)?;
    holder.remove_from_parent();
    let is_content = |n: &dom_query::NodeRef| n.is_element() && !n.has_class("ltx_block");
    if !cell.descendants().iter().any(is_content) {
        if starts_row {
            row_end.remove_from_parent();
        }
        cell.remove_from_parent();
    }
    Some(text)
}

/// The alignments of a box, each with the class of a drawing that has it.
const SIDES: [(&str, &str); 3] = [
    ("ltx_align_left", "ltx_align_left"),
    ("ltx_align_center", "ltx_centering"),
    ("ltx_align_right", "ltx_align_right"),
];

/// Gives a drawing the size the boxes around it alone (`\resizebox`,
/// `\scalebox`) scale it to, in place of the boxes.
fn apply_scale(drawing: &dom_query::NodeRef) {
    let [holder, inner, outer] = &drawing.ancestors(Some(3))[..] else {
        return;
    };
    let style = inner.attr("style").unwrap_or_default();
    let factors = style
        .split_once(" scale(")
        .and_then(|(_, rest)| rest.split_once(')')?.0.split_once(','))
        .and_then(|(x, y)| Some((x.parse::<f64>().ok()?, y.parse::<f64>().ok()?)));
    let Some((x, y)) = factors else {
        return;
    };
    let is_only = inner.has_class("ltx_transformed_inner")
        && inner.element_children().len() == 1
        && inner.text().trim() == drawing.text().trim();
    if !is_only || x != y || x <= 0.0 || style.contains("rotate") {
        return;
    }
    for (attr, start, end) in [
        ("width", "", ""),
        ("height", "", ""),
        ("style", "vertical-align:", "px"),
    ] {
        let value = drawing.attr(attr).unwrap_or_default();
        let size = value.strip_prefix(start).and_then(|v| v.strip_suffix(end));
        if let Some(size) = size.and_then(|v| v.parse::<f64>().ok()) {
            drawing.set_attr(attr, &format!("{start}{:.2}{end}", size * x));
        }
    }
    for (box_class, class) in SIDES {
        if outer.has_class(box_class) {
            drawing.add_class(class);
        }
    }
    outer.insert_before(holder);
    outer.remove_from_parent();
    apply_scale(drawing);
}

/// Replace a proof-final U+220E with a CSS-drawn end mark (`m-qed` in the
/// reader stylesheet). Only a trailing mark is touched: a symbol quoted
/// mid-proof stays text. Latexml leaves the mark bare, doubled (`\qed` plus
/// its own), or wrapped in MathML (`\qedhere` in math is a lone `mo`);
/// equation and item numbers after it are chrome, not content.
fn qed_box(proof: &dom_query::NodeRef) {
    let mut last: Option<dom_query::NodeRef> = None;
    for n in proof.descendants() {
        if n.is_text() && !n.text().trim().is_empty() && !in_chrome(&n) {
            last = Some(n);
        }
    }
    let Some(t) = last else {
        return;
    };
    let text = t.text().to_string();
    let trimmed = text.trim_end().to_string();
    let head = trimmed.trim_end_matches(QED).to_string();
    if head.len() == trimmed.len() {
        return;
    }
    if let Some(math) = math_ancestor(&t) {
        // The mark is all a MathML wrapper holds: drop the wrapper and
        // draw the mark after the formula, where it reads as the proof end.
        let mut qed_node = t;
        let mut at = t.parent();
        while let Some(p) = at {
            if !p.is_element() || p.has_name("math") || !is_qed_only(&p) {
                break;
            }
            qed_node = p;
            at = p.parent();
        }
        math.after_html(QED_MARK);
        qed_node.remove_from_parent();
        return;
    }
    t.after_html(QED_MARK);
    if head.trim().is_empty() {
        t.remove_from_parent();
    } else {
        t.set_text(head);
    }
}

/// The proof-final mark latexml emits, drawn in CSS instead (`U+220E`
/// renders as a solid box in fonts without the glyph).
const QED: char = '\u{220e}';
/// The CSS-drawn end mark replacing it.
const QED_MARK: &str = "<span class=\"m-qed\" role=\"img\" aria-label=\"End of proof\"></span>";

/// The `math` element a node sits inside, if any.
fn math_ancestor<'a>(n: &dom_query::NodeRef<'a>) -> Option<dom_query::NodeRef<'a>> {
    n.ancestors(None).into_iter().find(|a| a.has_name("math"))
}

/// Whether an element holds nothing but the mark (and whitespace).
fn is_qed_only(n: &dom_query::NodeRef) -> bool {
    let s = n.text();
    !s.trim().is_empty() && s.trim().chars().all(|c| c == QED)
}

/// Whether a text node is typeset chrome (an equation or item number),
/// which never counts as content after the mark.
fn in_chrome(n: &dom_query::NodeRef) -> bool {
    n.ancestors(None).into_iter().any(|a| {
        a.attr("class")
            .map(|c| c.to_string())
            .is_some_and(|c| c.split_whitespace().any(|t| t == "ltx_tag"))
    })
}

/// Removes the paper's own `\tableofcontents`, which the page's list takes the
/// place of, with the slide it was on when only that slide's title is left (a
/// slide is a section with no id).
fn drop_toc(toc: &dom_query::NodeRef) {
    let slide = toc
        .parent()
        .filter(|p| p.has_name("section") && p.id_attr().is_none());
    toc.remove_from_parent();
    if let Some(slide) = slide
        && slide
            .element_children()
            .iter()
            .all(|left| left.has_class("ltx_title"))
    {
        slide.remove_from_parent();
    }
}

struct Entry {
    id: String,
    text: String,
    children: Vec<Entry>,
}

/// The sections directly under `node` (latexml nests a subsection directly
/// in its section) that have an id and a heading, two levels deep.
fn contents(node: &dom_query::NodeRef, depth: usize) -> Vec<Entry> {
    let mut out = Vec::new();
    for child in node.element_children() {
        if !child.has_name("section") {
            continue;
        }
        let heading = child.element_children().into_iter().find(|c| {
            ["h1", "h2", "h3", "h4", "h5", "h6"]
                .iter()
                .any(|h| c.has_name(h))
        });
        if let (Some(id), Some(h)) = (child.id_attr(), heading) {
            out.push(Entry {
                id: id.to_string(),
                text: h.text().split_whitespace().collect::<Vec<_>>().join(" "),
                children: if depth == 0 {
                    contents(&child, depth + 1)
                } else {
                    Vec::new()
                },
            });
        }
    }
    out
}

fn write_entries(entries: &[Entry], out: &mut String) {
    out.push_str("<ol>");
    for e in entries {
        out.push_str(&format!(
            "<li><a href=\"#{}\">{}</a>",
            fold::attr(&e.id),
            fold::text(&e.text)
        ));
        if !e.children.is_empty() {
            write_entries(&e.children, out);
        }
        out.push_str("</li>");
    }
    out.push_str("</ol>");
}
