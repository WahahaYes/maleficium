//! The article the reader page shows: the converted document through the
//! reader pipeline, in the contract's order.
//!
//! 1. (the caller converted the main file: [`super::convert`])
//! 2. [`figures::embed`] makes every figure a bundle file or inline data;
//! 3. [`join`] pairs the widget placeholders with the sidecar and
//!    [`join::apply`] leaves a `<!--mount:ID-->` marker in each one's place;
//! 4. the markers become mount units ([`mount_unit`]), their posters
//!    embedded like the figures, before anything that drops comments;
//! 5. post-processing: the article element alone (no latexml page chrome),
//!    a contents list after the abstract, in-page links (citations to the
//!    bibliography, references to figures) made `#fragment` links and dead
//!    ones unlinked.
//!
//! Headings keep the numbers latexml typeset (`ltx_tag`): unnumbered
//! sections stay unnumbered. None of the problems found stops the article:
//! each becomes an [`Issue`] for the export report.

use super::figures::{self, FigureWarning};
use super::join::{self, JoinError};
use crate::bundle::fold;
use crate::widgets::PdfLink;

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

/// One widget's mount unit, as the page's script finds and mounts it.
pub struct Mount<'a> {
    pub id: &'a str,
    /// The rendered figure number or label, when the document gave one.
    pub figure: Option<&'a str>,
    pub label: Option<&'a str>,
    pub alt: &'a str,
    /// The typeset box, the frame's `--ar` pair until the live widget
    /// reports its height.
    pub width: f64,
    pub height: f64,
    /// The author's `width=` as a fraction of the line (`--fw`), when it is
    /// less than the full line.
    pub fraction: Option<f64>,
    /// Its folder, from the project root. The page is `<folder>/index.html`, a
    /// file of a folder export and a document of a single file.
    pub folder: &'a str,
    /// Its options, percent-encoded as `name=value&...`: the fragment of its
    /// page's address. Empty when it has none.
    pub options: &'a str,
    /// Its `poster=` file, relative to [`Input::main_dir`], or why it has none
    /// to show.
    pub poster: Result<&'a str, String>,
}

/// What the pipeline found wrong; never a reason to drop the article.
#[derive(Debug, Clone, PartialEq)]
pub enum Issue {
    /// A figure became a visible placeholder.
    Figure(FigureWarning),
    /// A widget shows a placeholder instead of a poster.
    Poster { widget: String, why: String },
    /// The widget placeholders and the sidecar disagree: the widgets are
    /// listed at the end of the article instead of in place.
    Join(JoinError),
    /// Elements latexml marked `ltx_ERROR` (an undefined macro shows as its
    /// raw TeX), grouped by macro name with the spots each one owns.
    Undefined(Vec<UndefinedMacro>),
}

/// One undefined macro and how many article spots show its raw TeX.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndefinedMacro {
    pub name: String,
    pub spots: usize,
}

/// The macro an `ltx_ERROR` span shows: its first `\name`, or the trimmed
/// raw TeX when the span holds none (an environment error shows `{name}`).
fn macro_name(text: &str) -> String {
    let mut rest = text;
    while let Some(at) = rest.find('\\') {
        let tail = &rest[at + 1..];
        let len = tail
            .char_indices()
            .take_while(|(_, c)| c.is_ascii_alphabetic() || *c == '@')
            .map(|(i, c)| i + c.len_utf8())
            .last()
            .unwrap_or(0);
        if len > 0 {
            return format!("\\{}", &tail[..len]);
        }
        rest = tail;
    }
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.is_empty() {
        return String::from("(unreadable TeX)");
    }
    flat.chars().take(32).collect()
}

/// Group span texts into per-macro counts, most spots first, ties by name.
fn group_undefined(texts: Vec<String>) -> Vec<UndefinedMacro> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for t in texts {
        *counts.entry(macro_name(&t)).or_default() += 1;
    }
    let mut groups: Vec<UndefinedMacro> = counts
        .into_iter()
        .map(|(name, spots)| UndefinedMacro { name, spots })
        .collect();
    groups.sort_by(|a, b| b.spots.cmp(&a.spots).then(a.name.cmp(&b.name)));
    groups
}

pub struct Input<'a> {
    /// The converted HTML document.
    pub html: &'a str,
    /// The main file's folder, which figure paths start from.
    pub main_dir: &'a Path,
    pub mode: figures::Mode,
    /// The compiled paper: its widgets and `\graphicspath` entries
    /// (relative to `main_dir`).
    pub paper: &'a crate::widgets::Paper,
    pub mounts: &'a [Mount<'a>],
    /// Where the contents list goes, if anywhere.
    pub contents: ContentsAt,
    /// Where the article holds [`PDF_LINK_SLOT`], for the reader to fill
    /// with the PDF download link: under the title block or at its end.
    pub pdf_link: PdfLink,
}

/// The empty paragraph the reader replaces with the PDF download link.
pub const PDF_LINK_SLOT: &str = "<p class=\"m-pdf-link\"></p>";

/// Where the article's contents list sits in the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentsAt {
    /// Under the title block: before the abstract, or before the opening
    /// text when there is none.
    BeforeAbstract,
    /// After the abstract, or before the first section when there is none.
    AfterAbstract,
    /// No contents list: the nav is not emitted.
    Nowhere,
}

pub struct Article {
    /// The `<article>` element.
    pub html: String,
    pub issues: Vec<Issue>,
    /// The figure and poster files read, by canonical path.
    pub files: Vec<PathBuf>,
}

/// The mount unit markup `reader.js` mounts a widget into: a figure that names
/// the widget's folder and options, with its poster's `src`, or a placeholder
/// of the same size without one. Its alt text is the
/// picture's `alt` and never visible text. Its caption is the document's
/// figure number or label alone, and a widget with neither has no caption.
pub fn mount_unit(m: &Mount, poster: Option<&str>) -> String {
    let ar = if m.width > 0.0 && m.height > 0.0 {
        format!("{:.2} / {:.2}", m.width, m.height)
    } else {
        "4 / 3".to_string()
    };
    let author = match m.fraction {
        Some(f) if f > 0.0 && f < 1.0 => format!("; --fw:{f:.3}"),
        _ => String::new(),
    };
    let name = m
        .figure
        .filter(|f| !f.is_empty())
        .or(m.label.filter(|l| !l.is_empty()));
    let cap = name.map_or(String::new(), |n| {
        format!(
            "<figcaption><strong>{}</strong></figcaption>",
            fold::text(n)
        )
    });
    let options = match m.options {
        "" => String::new(),
        o => format!(" data-options=\"{}\"", fold::attr(o)),
    };
    let alt = fold::attr(m.alt);
    let poster = match poster {
        Some(src) => format!(
            "<img class=\"poster\" src=\"{}\" alt=\"{alt}\">",
            fold::attr(src)
        ),
        None => {
            let label = if alt.is_empty() {
                String::new()
            } else {
                format!(" role=\"img\" aria-label=\"{alt}\"")
            };
            format!("<div class=\"poster m-no-poster\"{label}>Interactive figure</div>")
        }
    };
    format!(
        "<figure id=\"{id}\" data-widget=\"{id}\" data-folder=\"{folder}\"{options} style=\"--ar:{ar}{author}\"><div class=\"frame\">{poster}</div>{cap}</figure>",
        id = fold::attr(m.id),
        folder = fold::attr(m.folder),
    )
}

/// Runs steps 2 to 5. Fails only when the figures cannot be written at all
/// (the main file's folder is not a directory, or `figures/`
/// cannot be created).
pub fn build(input: Input) -> Result<Article, String> {
    let mut issues = Vec::new();
    let opts = figures::Options {
        graphics_paths: input.paper.graphics_paths.clone(),
    };
    let mut embedded = figures::embed(input.html, input.main_dir, &input.mode, &opts)?;
    issues.extend(embedded.warnings.into_iter().map(Issue::Figure));

    let joined = join::join(&embedded.html, &input.paper.widgets)
        .and_then(|j| join::apply(&embedded.html, &j));
    let mut html = joined.unwrap_or_else(|e| {
        issues.push(Issue::Join(e));
        embedded.html
    });

    // Step 4: markers to mount units, before any comment is dropped.
    let mut unplaced: Vec<String> = Vec::new();
    for m in input.mounts {
        let poster = m.poster.clone().and_then(|file| {
            embedded
                .figures
                .figure(file)
                .map_err(|e| format!("poster= {file}: {}", e.describe()))
        });
        let unit = mount_unit(m, poster.as_deref().ok());
        if let Err(why) = poster {
            issues.push(Issue::Poster {
                widget: m.id.to_string(),
                why,
            });
        }
        let marker = join::mount_marker(m.id);
        match html.find(&marker) {
            Some(at) => html.replace_range(at..at + marker.len(), &unit),
            None => unplaced.push(unit),
        }
    }

    let (post, undefined) = post_process(&html, &unplaced, input.contents, input.pdf_link);
    if !undefined.is_empty() {
        issues.push(Issue::Undefined(undefined));
    }
    Ok(Article {
        html: post,
        issues,
        files: embedded.figures.into_files().collect(),
    })
}

/// Step 5. Returns the article element's html and the `ltx_ERROR` spans
/// grouped by macro name.
fn post_process(
    html: &str,
    unplaced: &[String],
    contents_at: ContentsAt,
    pdf_link: PdfLink,
) -> (String, Vec<UndefinedMacro>) {
    let doc = dom_query::Document::from(html);
    let found = doc.select("article.ltx_document").first();
    let article = match found.nodes().first() {
        Some(n) => *n,
        None => {
            // Not latexml's page: take the body's content as the article.
            let body = doc
                .body()
                .map(|b| b.inner_html().to_string())
                .unwrap_or_default();
            return post_process(
                &format!("<article class=\"ltx_document\">{body}</article>"),
                unplaced,
                contents_at,
                pdf_link,
            );
        }
    };

    // The page colour is the reader theme's (`--m-paper`), not latexml's.
    page_background(&article);
    text_colour(&article);

    // A widget inside a captioned float: the float's caption is its caption.
    for fig in doc.select("figure[data-widget]").nodes() {
        let float = fig
            .ancestors(None)
            .into_iter()
            .find(|a| a.has_name("figure"));
        let captioned =
            float.is_some_and(|f| f.children().iter().any(|c| c.has_name("figcaption")));
        if captioned {
            let caps: Vec<_> = fig
                .children()
                .into_iter()
                .filter(|c| c.has_name("figcaption"))
                .collect();
            for cap in caps {
                cap.remove_from_parent();
            }
        }
    }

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

    // A proof folds: an open `<details>` whose summary is its run-in title,
    // so with scripts off and in print it reads open and can still be
    // folded by hand. The reader script folds proofs on load.
    for proof in doc.select("article.ltx_document div.ltx_proof").nodes() {
        fold_proof(proof);
    }

    // In-page links: a citation or reference to `page.html#x` becomes `#x`
    // when `x` is in the article; a fragment with no target is unlinked. A
    // listing's download arrow holds the listing's text.
    let ids: HashSet<String> = article
        .descendants()
        .iter()
        .filter_map(|n| n.id_attr().map(|i| i.to_string()))
        .collect();
    for a in doc.select("article.ltx_document a[href]").nodes() {
        let href = a.attr("href").map(|h| h.to_string()).unwrap_or_default();
        let lower = href.to_ascii_lowercase();
        if ["http://", "https://", "mailto:"]
            .iter()
            .any(|kept| lower.starts_with(kept))
            || (a.has_attr("download") && lower.starts_with("data:text/plain;base64,"))
        {
            continue;
        }
        match href.split_once('#') {
            Some((_, frag)) if ids.contains(frag) => a.set_attr("href", &format!("#{frag}")),
            _ => a.remove_attr("href"),
        }
    }

    let undefined = group_undefined(
        doc.select("article.ltx_document .ltx_ERROR")
            .nodes()
            .iter()
            .map(|n| n.text().to_string())
            .collect(),
    );

    // The title block: the title, then the authors and the date.
    let title_block = doc
        .select(
            "article.ltx_document > .ltx_title_document, \
             article.ltx_document > .ltx_authors, \
             article.ltx_document > .ltx_dates",
        )
        .last();
    let entries = contents(&article, 0);
    if entries.len() > 1 && contents_at != ContentsAt::Nowhere {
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
        if contents_at == ContentsAt::BeforeAbstract && abstract_.exists() {
            abstract_.before_html(nav);
        } else if contents_at == ContentsAt::BeforeAbstract && title_block.exists() {
            title_block.after_html(nav);
        } else if abstract_.exists() {
            abstract_.after_html(nav);
        } else if first_section.exists() {
            first_section.before_html(nav);
        } else {
            article.append_html(nav);
        }
    }
    // The slot is the only `.m-pdf-link`: the author's own never takes the
    // link's place.
    doc.select("article.ltx_document .m-pdf-link").remove();
    // Top: right under the title block, so before the abstract and a top
    // list.
    if pdf_link == PdfLink::Top {
        if title_block.exists() {
            title_block.after_html(PDF_LINK_SLOT);
        } else {
            article.prepend_html(PDF_LINK_SLOT);
        }
    }

    if !unplaced.is_empty() {
        let mut s = String::from(
            "<section class=\"m-unplaced\"><h2 class=\"ltx_title\">Interactive figures</h2>",
        );
        for unit in unplaced {
            s.push_str(unit);
        }
        s.push_str("</section>");
        article.append_html(s);
    }
    if pdf_link == PdfLink::End {
        article.append_html(PDF_LINK_SLOT);
    }
    (article.html().to_string(), undefined)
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

/// Turn latexml's `div.ltx_proof` into `<details class="ltx_proof" open>`
/// with its title (`Proof.`, or the author's `Proof of ...`) as the
/// `<summary>`. A proof latexml gave no title gets the plain one.
fn fold_proof(proof: &dom_query::NodeRef) {
    let title = proof
        .first_element_child()
        .filter(|c| c.has_class("ltx_title"))
        .map(|t| {
            let html = t.html().to_string();
            t.remove_from_parent();
            html
        })
        .unwrap_or_else(|| PROOF_TITLE.to_string());
    proof.rename("details");
    proof.set_attr("open", "");
    proof.prepend_html(format!(
        "<summary class=\"m-proof-summary\">{title}</summary>"
    ));
}

/// The title latexml gives a plain `proof`, for one that arrives without.
const PROOF_TITLE: &str =
    "<h6 class=\"ltx_title ltx_runin ltx_font_italic ltx_title_proof\">Proof.</h6>";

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

/// One heading anchor of a reader page, in document order: the section id
/// the editor-to-article sync scrolls to, with its heading text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Anchor {
    pub id: String,
    pub text: String,
}

/// The heading anchors of a rendered reader page: the same sections the
/// contents list links (top level plus one nesting level), flattened in
/// document order. Reads the article element only, so the JSON islands
/// (whose `<` bytes are escaped) can never contribute one.
pub fn anchors_of(page_html: &str) -> Vec<Anchor> {
    let doc = dom_query::Document::from(page_html);
    let found = doc.select("article.ltx_document").first();
    let Some(article) = found.nodes().first() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for e in contents(article, 0) {
        out.push(Anchor {
            id: e.id,
            text: e.text,
        });
        for c in e.children {
            out.push(Anchor {
                id: c.id,
                text: c.text,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests;
