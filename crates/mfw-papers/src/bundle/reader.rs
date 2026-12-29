//! The reader of an exported bundle: `index.html`, the paper itself as a
//! reflowed article (built by [`crate::reflow::article`]: title, authors,
//! abstract, contents, sections, math, figures, bibliography) with each
//! widget mounted where its figure sits: a sandboxed frame over its poster or
//! placeholder, which is the pre-load and no-script view. `paper.pdf` is beside
//! the page. One static page: inline css and script, no CDN, no request beyond
//! the bundle's own files.
//!
//! A widget's frame may run scripts and open links, downloads, forms and
//! dialogs, but never has an origin (`allow-same-origin`). It points at the
//! widget's page, `<folder>/index.html` beside this one, with the figure's
//! options in the fragment. A widget
//! mounts lazily: the poster stands until the figure nears the screen while the
//! page is visible, and only then does its frame get its document.

use super::fold;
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

/// The language and description `\\maleficiumpage` gives, as written, escaped:
/// the description goes right after `</title>`, where a host adds its own tags.
pub(super) struct Head {
    /// `<html lang>`: the author's tag, `en` when the paper names none.
    pub language: String,
    /// `<meta name="description">`: the author's text, else the abstract.
    pub description: Option<String>,
}

pub(super) struct Reader<'a> {
    pub title: &'a str,
    pub head: &'a Head,
    /// The `<article>`, mount units in place.
    pub article: &'a str,
    /// The text takes the whole width of `<main>`: `data-width="full"`.
    pub full_width: bool,
    /// The CSS of the paper's theme ([`crate::theme::Theme::css`]).
    pub theme_css: &'a str,
    /// The author's checked reader stylesheet ([`crate::reader_style`]),
    /// written after the reader's own so it wins at equal specificity.
    pub author_css: &'a str,
    /// Which page this is, for one that loads itself again once the
    /// `version.js` beside it names another.
    pub version: Option<u64>,
}

pub(super) fn render(r: &Reader) -> String {
    let mut page = format!(
        "<!doctype html><html lang=\"{}\"><head>{}<meta name=\"generator\" content=\"{GENERATOR} {}\"><title>",
        fold::attr(&r.head.language),
        fold::CHARSET_META,
        env!("CARGO_PKG_VERSION"),
    );
    page.push_str(&fold::text(r.title));
    page.push_str("</title>");
    if let Some(d) = &r.head.description {
        page.push_str(&format!(
            "<meta name=\"description\" content=\"{}\">",
            fold::attr(d)
        ));
    }
    page.push_str("<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><style>");
    page.push_str(r.theme_css);
    page.push_str(CSS);
    page.push_str(r.author_css);
    page.push_str("</style></head><body class=\"m-reader\"");
    if r.full_width {
        page.push_str(" data-width=\"full\"");
    }
    if let Some(version) = r.version {
        page.push_str(&format!(" data-version=\"{version}\""));
    }
    page.push_str("><main>");
    page.push_str("<noscript><p class=\"note\">Scripts are off, so the interactive figures do not run.</p></noscript>");
    page.push_str(r.article);
    // The colophon mirrors the PDF footer mark. It ends the paper, inside
    // main, so a host's chrome after main follows it; it prints too.
    let mark = base64::engine::general_purpose::STANDARD.encode(MARK);
    page.push_str(&format!(
        "<footer class=\"m-colophon\"><a class=\"m-made-with\" href=\"{HOME}\" target=\"_blank\" rel=\"noopener noreferrer\"><img class=\"m-mark\" alt=\"Maleficium\" src=\"data:image/svg+xml;base64,{mark}\"><span class=\"m-made-with-text\">Made with Maleficium</span></a></footer>"
    ));
    page.push_str("</main>");
    let js = JS.replace(
        "__TOKENS__",
        &serde_json::json!(crate::theme::widget_tokens()).to_string(),
    );
    page.push_str(&format!("<script>{js}</script></body></html>\n"));
    page
}
