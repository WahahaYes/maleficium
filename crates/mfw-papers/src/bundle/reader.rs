//! The page of an exported paper, `index.html`: the reflowed article
//! ([`crate::reflow::article`]) with each widget's poster where its figure
//! sits, one style sheet and one script inline. The page asks for nothing but
//! the bundle's own files. `reader.js` puts a widget's page over its poster.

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
    pub author_style: &'a str,
    /// Which page this is, for one that loads itself again once the
    /// `version.js` beside it names another.
    pub version: Option<u64>,
}

pub(super) fn render(r: &Reader) -> String {
    let description = r.head.description.as_deref().map_or(String::new(), |d| {
        format!("<meta name=\"description\" content=\"{}\">", fold::attr(d))
    });
    let width = if r.full_width {
        " data-width=\"full\""
    } else {
        ""
    };
    let version = r
        .version
        .map_or(String::new(), |v| format!(" data-version=\"{v}\""));
    let mark = base64::engine::general_purpose::STANDARD.encode(MARK);
    let tokens = serde_json::json!(crate::theme::widget_tokens()).to_string();
    // The colophon ends the paper, inside main, so a host's own footer follows it.
    [
        "<!doctype html><html lang=\"",
        &fold::attr(&r.head.language),
        "\"><head>",
        fold::CHARSET_META,
        &format!("<meta name=\"generator\" content=\"{GENERATOR} {}\"><title>", env!("CARGO_PKG_VERSION")),
        &fold::text(r.title),
        "</title>",
        &description,
        "<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><style>",
        r.theme_css,
        CSS,
        "</style>",
        r.author_style,
        "</head><body class=\"m-reader\"",
        width,
        &version,
        "><main><noscript><p>Scripts are off, so the interactive figures do not run.</p></noscript>",
        r.article,
        &format!("<footer class=\"m-colophon\"><a class=\"m-made-with\" href=\"{HOME}\" target=\"_blank\" rel=\"noopener noreferrer\"><img class=\"m-mark\" alt=\"\" src=\"data:image/svg+xml;base64,{mark}\">Made with Maleficium</a></footer></main><script>"),
        &JS.replace("__TOKENS__", &tokens),
        "</script></body></html>\n",
    ]
    .concat()
}
