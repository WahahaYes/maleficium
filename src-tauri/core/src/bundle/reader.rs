//! The reader of an exported bundle: `index.html`, the paper itself as a
//! reflowed article (built by [`crate::reflow::article`]: title, authors,
//! abstract, contents, sections, math, figures, bibliography) with each
//! widget mounted where its figure sits: a sandboxed frame over its poster or
//! placeholder, which is the pre-load and no-script view. A folder ships
//! `paper.pdf` beside the page; a single file carries it only when the paper
//! asks for the download link (`\\maleficiumpdflink`). One static page:
//! inline css and script, no CDN, no request beyond the bundle's own files.
//!
//! A widget's frame may run scripts and open links, downloads, forms and
//! dialogs, but never has an origin (`allow-same-origin`). It points at the
//! widget's page, `<folder>/index.html` beside this one, or in a single file a
//! `blob:` URL of it, with the figure's options in the fragment. A widget mounts lazily: the poster stands until the figure nears the
//! screen while the page is visible, and only then does its frame get its
//! document.

use super::fold;
use crate::reflow::article::PDF_LINK_SLOT;
use crate::widgets::{Contents, Measure, PdfLink};
use base64::Engine;

const CSS: &str = include_str!("../../../../embed-runtime/reader/reader.css");
const JS: &str = include_str!("../../../../embed-runtime/reader/reader.js");
/// The Maleficium mark (re-authored as SVG from the CC0 `maleficium-mark.pdf`).
const MARK: &str = include_str!("../../../../embed-runtime/reader/mark.svg");
/// Where the "Made with Maleficium" colophon links, like `\mlHome`.
const HOME: &str = "https://github.com/WahahaYes/maleficium";

/// The name in the page's `<meta name="generator">`, before a space and the
/// version. An export replaces only a folder whose page has it.
pub(super) const GENERATOR: &str = "Maleficium";

/// The author's head defaults (`\\maleficiumlanguage`,
/// `\\maleficiumdescription`, `\\maleficiumcanonical`) as written,
/// escaped: written right after `</title>`, where a host adds its own tags.
pub(super) struct Head {
    /// `<html lang>`: the author's tag, `en` when the paper names none.
    pub language: String,
    /// `<meta name="description">`: the author's text, else the abstract.
    pub description: Option<String>,
    /// `<link rel="canonical">`: the author's url.
    pub canonical: Option<String>,
}

pub(super) struct Reader<'a> {
    pub title: &'a str,
    pub head: &'a Head,
    /// The sanitized `<article>`, mount units in place; unless the link is
    /// [`PdfLink::Off`] it holds [`PDF_LINK_SLOT`] where the link goes.
    pub article: &'a str,
    /// Where the contents list goes, for the page script to put it there.
    pub contents: Contents,
    /// The article column width: a closed token, rendered as a
    /// `data-measure` override of the theme's `--m-measure`.
    pub measure: Measure,
    /// The pdf bytes of a single-file bundle; `None` is a folder, which
    /// ships `paper.pdf` beside the page.
    pub pdf: Option<&'a [u8]>,
    /// Where the page offers the PDF as a download.
    pub pdf_link: PdfLink,
    /// The widgets' documents, as the `<script type="application/json">`
    /// island a single file's page reads; empty in a folder.
    pub islands: &'a str,
    /// The page of the app's Article tab, which takes the offline policy.
    pub article_tab: bool,
    /// The paper's theme, and its CSS ([`crate::theme::Theme::css`]): the
    /// page is styled by the one and hands the other's values to every
    /// widget, so chrome and widgets agree.
    pub theme: &'a crate::theme::Theme,
    pub theme_css: &'a str,
    /// The author's checked reader stylesheet ([`crate::reader_style`]),
    /// written after the reader's own so it wins at equal specificity.
    pub author_css: &'a str,
}

/// The reader page's policy. A `blob:` widget inherits it, so a single file has
/// none and the Article tab's is offline. A folder's widgets are documents of
/// their own.
fn policy(folder: bool, article_tab: bool) -> Option<&'static str> {
    if article_tab {
        Some(fold::ARTICLE_TAB_POLICY)
    } else {
        folder.then_some(fold::FOLDER_READER_POLICY)
    }
}

/// The download link paragraph: the PDF inline as a `data:` url in a single
/// file, `paper.pdf` beside the page in a folder.
fn pdf_link(pdf: Option<&[u8]>) -> String {
    let href = match pdf {
        Some(pdf) => format!(
            "data:application/pdf;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(pdf)
        ),
        None => "paper.pdf".to_string(),
    };
    format!(
        "<p class=\"m-pdf-link\"><a id=\"pdf-link\" href=\"{href}\" download=\"paper.pdf\">Download PDF</a></p>"
    )
}

pub(super) fn render(r: &Reader) -> String {
    let folder = r.pdf.is_none();
    let policy = policy(folder, r.article_tab).map(fold::meta_csp);
    let mut page = format!(
        "<!doctype html><html lang=\"{}\"><head>{}{}<meta name=\"generator\" content=\"{GENERATOR} {}\"><title>",
        fold::attr(&r.head.language),
        policy.unwrap_or_default(),
        fold::CHARSET_META,
        env!("CARGO_PKG_VERSION")
    );
    page.push_str(&fold::text(r.title));
    page.push_str("</title>");
    if let Some(d) = &r.head.description {
        page.push_str(&format!(
            "<meta name=\"description\" content=\"{}\">",
            fold::attr(d)
        ));
    }
    if let Some(c) = &r.head.canonical {
        page.push_str(&format!(
            "<link rel=\"canonical\" href=\"{}\">",
            fold::attr(c)
        ));
    }
    page.push_str("<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><style>");
    page.push_str(r.theme_css);
    page.push_str(CSS);
    page.push_str(r.author_css);
    page.push_str("</style></head><body class=\"m-reader\"");
    // Only what is not the default rides along, as its closed token. The
    // widths of the measures live in reader.css: `default` is the theme's
    // 68ch.
    if r.contents != Contents::default() {
        page.push_str(&format!(" data-contents=\"{}\"", r.contents.token()));
    }
    if r.measure != Measure::default() {
        page.push_str(&format!(" data-measure=\"{}\"", r.measure.token()));
    }
    // There the reader refuses what needs the network, and says so.
    if r.article_tab {
        page.push_str(" data-offline");
    }
    page.push_str("><main>");
    page.push_str("<noscript><p class=\"note\">Scripts are off, so the interactive figures do not run.</p></noscript>");
    match r.pdf_link {
        PdfLink::Off => page.push_str(r.article),
        PdfLink::Top | PdfLink::End => {
            page.push_str(&r.article.replacen(PDF_LINK_SLOT, &pdf_link(r.pdf), 1));
        }
    }
    // The colophon mirrors the PDF footer mark. It ends the paper, inside
    // main, so a host's chrome after main follows it; it holds in every
    // profile and prints.
    let mark = base64::engine::general_purpose::STANDARD.encode(MARK);
    page.push_str(&format!(
        "<footer class=\"m-colophon\"><a class=\"m-made-with\" href=\"{HOME}\" target=\"_blank\" rel=\"noopener noreferrer\"><img class=\"m-mark\" alt=\"Maleficium\" src=\"data:image/svg+xml;base64,{mark}\"><span class=\"m-made-with-text\">Made with Maleficium</span></a></footer>"
    ));
    page.push_str("</main>");
    page.push_str(r.islands);
    page.push_str(&super::island("mfw-theme", &r.theme.json()));
    let js = JS.replace("__FOLDER__", if folder { "true" } else { "false" });
    page.push_str(&format!("<script>{js}</script></body></html>\n"));
    page
}

#[cfg(test)]
mod tests {
    use super::*;

    const ARTICLE: &str = "<article class=\"ltx_document\"><h1 class=\"ltx_title ltx_title_document\">T</h1><figure id=\"fig-a\" data-widget=\"fig-a\" data-folder=\"widgets/a\" style=\"--ar:2.00 / 1.00\"><div class=\"frame\"><img class=\"poster\" src=\"figures/aa.png\" alt=\"A\"></div><figcaption>A</figcaption></figure></article>";

    fn page(folder: bool) -> String {
        page_with(folder, Measure::Default)
    }

    fn no_head() -> Head {
        Head {
            language: "en".into(),
            description: None,
            canonical: None,
        }
    }

    fn page_with(folder: bool, measure: Measure) -> String {
        render_page(folder, measure, &no_head(), "", PdfLink::Off)
    }

    fn page_link(folder: bool, pdf_link: PdfLink) -> String {
        render_page(folder, Measure::Default, &no_head(), "", pdf_link)
    }

    fn render_page(
        folder: bool,
        measure: Measure,
        head: &Head,
        author_css: &str,
        pdf_link: PdfLink,
    ) -> String {
        let theme = crate::theme::Theme::house();
        // The article builder marks the spot: under the title, or at its end.
        let article = match pdf_link {
            PdfLink::Top => ARTICLE.replace("</h1>", &format!("</h1>{PDF_LINK_SLOT}")),
            PdfLink::End => ARTICLE.replace("</article>", &format!("{PDF_LINK_SLOT}</article>")),
            PdfLink::Off => ARTICLE.to_string(),
        };
        render(&Reader {
            title: "T & <title>",
            head,
            article: &article,
            contents: Contents::Left,
            measure,
            pdf: if folder { None } else { Some(b"%PDF-1.4 x") },
            pdf_link,
            islands: "<script type=\"application/json\" id=\"mfw-widgets\">{}</script>",
            article_tab: false,
            theme: &theme,
            theme_css: &theme.css().unwrap(),
            author_css,
        })
    }

    #[test]
    fn the_author_stylesheet_comes_after_the_reader_rules() {
        let red = ".m-reader .ltx_title_document{border-bottom:2px solid red}";
        let page = render_page(false, Measure::Default, &no_head(), red, PdfLink::Off);
        let theme_css = crate::theme::Theme::house().css().unwrap();
        let author = page.find("border-bottom:2px solid red").unwrap();
        let reader = page.find(CSS.trim()).unwrap();
        assert!(page.find(&theme_css).unwrap() < reader && reader < author);
    }

    #[test]
    fn the_measure_flag_overrides_the_article_column_with_a_closed_token() {
        let default = page(false);
        assert!(
            !default.contains("<body class=\"m-reader\" data-measure"),
            "default is the theme's 68ch"
        );
        for (measure, width) in [(Measure::Narrow, "56ch"), (Measure::Wide, "80ch")] {
            let h = page_with(false, measure);
            let token = measure.token();
            assert!(
                h.contains(&format!(
                    "<body class=\"m-reader\" data-measure=\"{token}\">"
                )),
                "{token}"
            );
            assert!(
                h.contains(&format!(".m-reader[data-measure='{token}']")),
                "{token} has its override rule"
            );
            assert!(
                h.contains(&format!("--m-measure: {width};")),
                "{token} maps to its closed width"
            );
        }
    }

    #[test]
    fn the_body_carries_where_the_contents_list_goes() {
        let theme = crate::theme::Theme::house();
        let head = no_head();
        for folder in [false, true] {
            let body = |contents| {
                let h = render(&Reader {
                    title: "T",
                    head: &head,
                    article: ARTICLE,
                    contents,
                    measure: Measure::Default,
                    pdf: (!folder).then_some(b"%PDF"),
                    pdf_link: PdfLink::Off,
                    islands: "",
                    article_tab: false,
                    theme: &theme,
                    theme_css: "",
                    author_css: "",
                });
                let at = h.find("<body").unwrap();
                h[at..].split_once("<main>").unwrap().0.to_string()
            };
            assert_eq!(
                body(Contents::Margin),
                "<body class=\"m-reader\" data-contents=\"margin\">"
            );
            // The page script's own default.
            assert_eq!(body(Contents::Left), "<body class=\"m-reader\">");
        }
    }

    #[test]
    fn the_page_is_the_article_with_the_pdf_not_embedded() {
        for folder in [false, true] {
            let h = page(folder);
            let main = &h[h.find("<main>").unwrap()..h.find("</main>").unwrap()];
            assert!(main.contains(ARTICLE), "the article goes in as given");
            assert!(h.contains("<title>T &amp; &lt;title&gt;</title>"));
            // A browser reads a page with no charset in its head as
            // windows-1252 and the math turns to mojibake.
            let head = &h[..h.find("</head>").unwrap()];
            assert!(head.contains("<meta charset=\"utf-8\">"), "{head}");
            assert!(h.contains("<noscript>"));
            for gone in ["<object", "id=\"pdf\"", "id=\"widgets\"", "<embed"] {
                assert!(!h.contains(gone), "{gone}");
            }
        }
    }

    #[test]
    fn a_widget_frame_has_no_origin_and_may_not_move_the_page() {
        let tokens = "'allow-scripts allow-popups allow-popups-to-escape-sandbox allow-downloads allow-forms allow-modals'";
        // The guard frames a widget opened on its own the same way.
        let guard = fold::widget_document("");
        assert!(guard.contains(&format!("sandbox=\"{}\"", tokens.trim_matches('\''))));
        for folder in [false, true] {
            let h = page(folder);
            assert_eq!(h.matches(tokens).count(), 1);
            assert!(h.contains("f.setAttribute('sandbox', SANDBOX);"));
        }
        let h = page(false);
        let (markup, _) = h.split_once("<script>").unwrap();
        assert!(
            !markup.contains("<iframe"),
            "frames are made by the page's own script, after its listener"
        );
    }

    #[test]
    fn the_reader_rules_reach_only_main_and_its_own_classes() {
        // A host puts its chrome in <body> beside <main>: no reader rule may
        // style it. Below .m-reader every selector goes through main or an
        // m- class, or is main's own box, which a host overrides; outside it
        // only box-sizing, smooth scrolling and m- classes.
        let css = regex::Regex::new(r"(?s)/\*.*?\*/")
            .unwrap()
            .replace_all(CSS, "");
        let reader =
            regex::Regex::new(r"^(?:body)?\.m-reader\S*$|^:where\(\.m-reader[^)]*\) main$")
                .unwrap();
        let scoped =
            regex::Regex::new(r"^(?:body)?\.m-reader\S*\s+(?::where\(main\)|main\b|\.m-)").unwrap();
        let mut stray = Vec::new();
        for prelude in regex::Regex::new(r"([^{};]+)\{")
            .unwrap()
            .captures_iter(&css)
        {
            let prelude = prelude[1].trim();
            if prelude.starts_with('@') {
                continue;
            }
            for sel in prelude
                .split(',')
                .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
            {
                let own = reader.is_match(&sel) || scoped.is_match(&sel);
                let page_wide = matches!(sel.as_str(), "*" | "html")
                    || (sel.starts_with(".m-") && !sel.starts_with(".m-reader"));
                if !own && !page_wide {
                    stray.push(sel);
                }
            }
        }
        assert!(stray.is_empty(), "reader rules outside main: {stray:?}");
    }

    #[test]
    fn the_host_anchors_hold_in_every_profile() {
        // A host freezes an export and adds its own head tags and chrome
        // at build time: these anchors are a promise kept across bundle
        // formats, so a format bump never moves them.
        for folder in [false, true] {
            let h = page(folder);
            let head = &h[..h.find("</head>").unwrap()];
            let after_head = &head[head.find("<head>").unwrap() + "<head>".len()..];
            // 1. Exactly one title: hosts insert their tags after it.
            assert_eq!(head.matches("<title>").count(), 1, "{folder}");
            assert_eq!(head.matches("</title>").count(), 1, "{folder}");
            // 2. Exactly one bare main start tag: hosts insert after it.
            assert_eq!(h.matches("<main").count(), 1, "{folder}");
            assert_eq!(h.matches("<main>").count(), 1, "{folder}");
            // ...and one end tag, both children of body: hosts wrap main in
            // their own layout and add chrome before and after it.
            assert_eq!(h.matches("</main>").count(), 1, "{folder}");
            let body = h.find("<body").unwrap();
            assert!(
                h[body..].split_once('>').unwrap().1.starts_with("<main>"),
                "{folder}"
            );
            let after = &h[h.find("</main>").unwrap() + "</main>".len()..];
            assert!(
                after.starts_with('<') && !after.starts_with("</"),
                "{folder}: {after:.40}"
            );
            // The colophon ends main, so a host's footer comes after it.
            assert!(
                h.contains("Made with Maleficium</span></a></footer></main>"),
                "{folder}"
            );
            // 3. A folder's policy is first in head and allows inline styles,
            // so a host's <style> keeps working (JSON-LD is data, never run).
            // A single file has none.
            let first = if folder {
                "<meta http-equiv=\"Content-Security-Policy\""
            } else {
                "<meta charset=\"utf-8\"><meta name=\"generator\" content=\"Maleficium "
            };
            assert!(after_head.starts_with(first), "{folder}: {after_head}");
        }
        assert!(fold::FOLDER_READER_POLICY.contains("style-src 'self' 'unsafe-inline';"));
    }

    #[test]
    fn the_author_head_defaults_follow_the_title_escaped() {
        let head = Head {
            language: "pt-BR".into(),
            description: Some("Gaze \"picks\" <objects> & more".into()),
            canonical: Some("https://example.org/posts/gaze/?a=1&b=2".into()),
        };
        for folder in [false, true] {
            let h = render_page(folder, Measure::Default, &head, "", PdfLink::Off);
            assert!(
                h.starts_with("<!doctype html><html lang=\"pt-BR\"><head>"),
                "{folder}"
            );
            assert!(
                h.contains("</title><meta name=\"description\" content=\"Gaze &quot;picks&quot; &lt;objects&gt; &amp; more\"><link rel=\"canonical\" href=\"https://example.org/posts/gaze/?a=1&amp;b=2\"><meta name=\"viewport\""),
                "{folder}: {h}"
            );
            assert_eq!(h.matches("<title>").count(), 1);
        }
        // With none set, the head holds neither tag.
        let bare = page(true);
        assert!(!bare.contains("name=\"description\"") && !bare.contains("rel=\"canonical\""));
    }

    #[test]
    fn each_page_has_the_policy_its_widgets_may_inherit() {
        // A folder's widgets are documents of their own, which may leave for
        // any https address.
        let folder = page(true);
        assert_eq!(fold::policy_of(&folder), fold::FOLDER_READER_POLICY);
        assert!(folder.contains("frame-src 'self' https:;"));
        // A single file's inherit the page's, so it has none.
        assert!(!page(false).contains("http-equiv"));
        // The Article tab's is the offline one in either profile: no host, and
        // no frame but the page's own.
        for folder in [false, true] {
            assert_eq!(policy(folder, true), Some(fold::ARTICLE_TAB_POLICY));
        }
        assert!(
            ["http:", "https:", "ws", "'self'", "*"]
                .iter()
                .all(|open| !fold::ARTICLE_TAB_POLICY.contains(open)),
            "{}",
            fold::ARTICLE_TAB_POLICY
        );
    }

    #[test]
    fn the_pdf_link_is_opt_in_under_the_title_or_before_the_colophon() {
        for folder in [false, true] {
            let off = page_link(folder, PdfLink::Off);
            assert!(!off.contains("id=\"pdf-link\""), "{folder}");
            assert!(!off.contains("data:application/pdf"), "{folder}: no bytes");
            let href = if folder {
                "paper.pdf".to_string()
            } else {
                format!(
                    "data:application/pdf;base64,{}",
                    base64::engine::general_purpose::STANDARD.encode(b"%PDF-1.4 x")
                )
            };
            let link = format!(
                "<p class=\"m-pdf-link\"><a id=\"pdf-link\" href=\"{href}\" download=\"paper.pdf\">Download PDF</a></p>"
            );
            let top = page_link(folder, PdfLink::Top);
            assert_eq!(top.matches("id=\"pdf-link\"").count(), 1, "{folder}");
            assert!(
                top.contains(&format!("T</h1>{link}<figure")),
                "{folder}: under the title"
            );
            let end = page_link(folder, PdfLink::End);
            assert_eq!(end.matches("id=\"pdf-link\"").count(), 1, "{folder}");
            assert!(
                end.contains(&format!("{link}</article><footer class=\"m-colophon\">")),
                "{folder}: ending the article, before the colophon"
            );
        }
    }

    #[test]
    fn nothing_is_loaded_from_another_origin() {
        let url =
            regex::Regex::new(r#"(?i)(?:src|href|data|action)\s*=\s*["']?(?:https?:)?//"#).unwrap();
        for folder in [false, true] {
            let h = page(folder);
            // A link out is navigation, not a load: the colophon's is the only one.
            let colophon = format!("href=\"{HOME}\"");
            assert_eq!(h.matches(&colophon).count(), 1);
            assert!(!url.is_match(&h.replace(&colophon, "")));
            assert!(!h.contains("@import") && !h.contains("<link "));
        }
    }

    #[test]
    fn plain_figures_fill_their_float_whatever_the_source_pixels() {
        let h = page(false);
        assert!(
            h.contains("figure img.ltx_graphics") && h.contains("width: 100%"),
            "a figure's image fills its float, however small its source"
        );
    }

    #[test]
    fn a_figure_goes_live_on_its_widgets_first_height() {
        // The poster covers the frame until the widget reports the height of
        // its loaded, themed page, so a screenshot never catches a mounted
        // but blank widget.
        let h = page(false);
        let size = &h[h.find("function size(rec, h)").unwrap()..];
        let live = &size[..size.find("requestAnimationFrame").unwrap()];
        assert!(live.contains("rec.fig.setAttribute('data-state', 'ready')"));
        assert_eq!(h.matches("classList.add('live')").count(), 1);
    }

    #[test]
    fn widgets_mount_when_near_the_screen_and_visible() {
        let h = page(false);
        assert!(h.contains("new IntersectionObserver("));
        assert!(h.contains("document.visibilityState === 'hidden'"));
        assert!(h.contains("fig.setAttribute('data-state', 'deferred')"));
        // The widget documents are read at the first mount, not at load.
        assert!(h.contains("var docs = null;"));
        assert!(!h.contains("var docs = island("));
    }

    #[test]
    fn the_page_css_and_the_widget_tokens_come_from_one_theme() {
        let h = page(false);
        let theme = crate::theme::Theme::house();
        assert!(h.contains(&theme.css().unwrap()));
        let island = format!(
            "<script type=\"application/json\" id=\"mfw-theme\">{}</script>",
            serde_json::to_string(&theme.json())
                .unwrap()
                .replace('<', "\\u003c")
        );
        assert!(
            h.contains(&island),
            "the reader hands widgets the record's values"
        );
        assert!(h.contains("island('mfw-theme')"));
    }
}
