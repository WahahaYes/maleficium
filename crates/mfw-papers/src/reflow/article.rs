//! The article of the page: what latexml made of the paper, parsed once, with
//! one function for each thing that a page needs otherwise. Nothing that is
//! wrong in it stops the export: each is a warning.

use super::drawing;
use super::figures::Figures;
use crate::bundle::{BundleWarning, BundleWarningKind, fold};
use crate::widgets::{Contents, Paper, Widget};
use mfw_structure::patterns;

use dom_query::{Document, NodeRef, Selection};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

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
    let article = doc.select_single("article.ltx_document");
    if !article.exists() {
        return Err("the converter wrote no article".to_string());
    }
    let mut figures = Figures {
        main_dir,
        paths: &paper.graphics_paths,
        files: BTreeMap::new(),
        read: HashMap::new(),
    };
    let mut warnings = Vec::new();
    // `reader.js` loads the folder that it names. Only a widget of the record has one.
    article.select("[data-widget]").remove_attr("data-widget");
    show_figures(&article, &mut figures, &mut warnings);
    place_widgets(&article, &paper.widgets, &mut figures, &mut warnings);
    plain_math(&article);
    // The last first: one that joins its text takes those before it along.
    for svg in article.select("svg").nodes().iter().rev() {
        drawing::place(svg);
    }
    draw_proof_ends(&article);
    let mut undefined = BTreeMap::new();
    for command in article.select(".ltx_ERROR, .undefined").iter() {
        let text = command.text();
        let name = patterns::MACRO_NAME
            .find(&text)
            .map_or(text.trim(), |m| m.as_str());
        *undefined.entry(name.to_string()).or_default() += 1;
    }
    add_contents(&doc, &article, paper.reader.contents);
    keep_inert(&article, &figures.files);
    if paper.reader.pdf_link {
        under_title(
            &doc,
            &article,
            "<p class=\"m-pdf-link\"><a id=\"pdf-link\" href=\"paper.pdf\" download=\"paper.pdf\">Download PDF</a></p>",
        );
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

/// Takes the page's own colours off the math, where latexml repeats them on each
/// sign: the background and the colour that most of the text has. Math on
/// another background keeps its colour.
fn plain_math(article: &Selection) {
    for (name, attr) in [
        ("--ltx-bg-color:", "mathbackground"),
        ("--ltx-fg-color:", "mathcolor"),
    ] {
        let own = |style: &str| Some(style.split_once(name)?.1.split(';').next()?.to_string());
        let mut letters: BTreeMap<Option<String>, usize> = BTreeMap::new();
        let nodes = article.nodes()[0].descendants();
        for text in nodes.iter().filter(|n| n.is_text()) {
            let colour = text
                .ancestors(None)
                .iter()
                .find_map(|a| own(&a.attr("style")?));
            *letters.entry(colour).or_default() += text.text().trim().len();
        }
        let Some((Some(most), _)) = letters.into_iter().max_by_key(|(_, n)| *n) else {
            continue;
        };
        for sign in nodes
            .iter()
            .filter(|n| n.attr(attr).as_deref() == Some(&most))
        {
            if attr == "mathbackground" || !sign.has_attr("mathbackground") {
                sign.remove_attr(attr);
            }
        }
    }
}

/// Draws the mark at a proof's end by CSS: a font without it shows a solid box. One
/// that ends a formula stands after it, and one inside is a sign of the formula.
fn draw_proof_ends(article: &Selection) {
    const MARK: &str = "\u{220e}";
    const DRAWN: &str = "<span class=\"m-qed\" role=\"img\" aria-label=\"End of proof\"></span>";
    for text in article.nodes()[0].descendants() {
        if !text.is_text() || !text.text().contains(MARK) {
            continue;
        }
        let around = text.ancestors(None);
        let Some(depth) = around.iter().position(|a| a.has_name("math")) else {
            text.replace_with_html(fold::text(&text.text()).replace(MARK, DRAWN));
            continue;
        };
        let ends = |a: &NodeRef| a.next_element_sibling().is_none();
        let is_last = around[..depth].iter().all(ends)
            && around[..depth].iter().skip(1).all(|a| a.has_name("mrow"));
        if is_last && depth > 0 && text.text().trim() == MARK {
            around[depth].after_html(DRAWN);
            around[0].remove_from_parent();
        } else {
            text.set_text(text.text().replace(MARK, "\u{25a1}"));
        }
    }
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
fn keep_inert(article: &Selection, figures: &BTreeMap<String, Vec<u8>>) {
    let root = article.nodes()[0];
    let ids: HashSet<String> = root
        .descendants()
        .iter()
        .filter_map(|n| n.id_attr().map(|i| i.to_string()))
        .collect();
    for n in std::iter::once(root).chain(root.descendants()) {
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
                "src" => figures.contains_key(&*attr.value) || starts(&"data:image/"),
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

/// Adds the contents list, in place of the paper's own, when there is more than
/// one section to list.
fn add_contents(doc: &Document, article: &Selection, at: Contents) {
    let sections = article.children().filter("section[id]");
    if at == Contents::Off || sections.length() < 2 {
        return;
    }
    // With the slide it is on, when that has only a title beside it.
    let slide = "section:not([id]):has(> .ltx_toc_toc):not(:has(> :not(.ltx_title, .ltx_toc_toc)))";
    article.select(&format!("{slide}, .ltx_toc_toc")).remove();
    let nav = format!(
        "<nav class=\"m-contents\" aria-label=\"Contents\"><h2 class=\"m-contents-title\">Contents</h2>{}</nav>",
        entries(&sections, true)
    );
    let summary = doc.select("article > .ltx_abstract").last();
    if at == Contents::Top {
        under_title(doc, article, &nav);
        return;
    }
    // The stylesheet sets it beside the text when there is room.
    article.nodes()[0].add_class("m-has-contents");
    if summary.exists() {
        summary.after_html(nav);
    } else {
        doc.select("article > section").first().before_html(nav);
    }
}

/// The titles of `sections` as a list, and of those right in them.
fn entries(sections: &Selection, deeper: bool) -> String {
    let mut list = String::new();
    for section in sections.iter() {
        let title = section.children().filter(".ltx_title").first().text();
        let inner = section.children().filter("section[id]");
        list.push_str(&format!(
            "<li><a href=\"#{}\">{}</a>{}</li>",
            fold::attr(&section.attr_or("id", "")),
            fold::text(&title.split_whitespace().collect::<Vec<_>>().join(" ")),
            if deeper {
                entries(&inner, false)
            } else {
                String::new()
            }
        ));
    }
    if list.is_empty() {
        list
    } else {
        format!("<ol>{list}</ol>")
    }
}

/// Puts `html` under the title, the authors and the date.
fn under_title(doc: &Document, article: &Selection, html: &str) {
    let title = doc
        .select("article > .ltx_title_document, article > .ltx_authors, article > .ltx_dates")
        .last();
    if title.exists() {
        title.after_html(html);
    } else {
        article.prepend_html(html);
    }
}
