//! The reader of an exported bundle: `index.html`, the paper itself as a
//! reflowed article (built by [`crate::reflow::article`]: title, authors,
//! abstract, contents, sections, math, figures, bibliography) with each
//! widget mounted where its figure sits, a sandboxed frame over its poster,
//! the poster being the pre-load and no-script view. `paper.pdf` is the
//! version of record, offered as a download. One static page: inline css and
//! script, no CDN, no request beyond the bundle's own files.
//!
//! Frames are `sandbox="allow-scripts"` and nothing else, never
//! `allow-same-origin` (the 2026-09-30 browser export spike). A single-file
//! bundle mounts each folded widget document as `srcdoc`; a folder bundle
//! points the frame at `widgets/<id>/index.html` (http or https only: over
//! file:// the page says so instead of showing a broken view). A widget
//! mounts lazily: its poster stands until the figure nears the screen while
//! the page is visible, and only then does its frame get its document.

use super::flags::Measure;
use super::fold;
use base64::Engine;

const CSS: &str = include_str!("../../../../embed-runtime/reader/reader.css");
const JS: &str = include_str!("../../../../embed-runtime/reader/reader.js");
/// The live-equation formula interpreter (`embed-runtime/src/expr.ts`, built
/// by `npm run build:runtimes`): inlined only when the paper has live
/// equations, before `reader.js`, which reads it as `mfwExpr`.
const EXPR: &str = include_str!("../../../../embed-runtime/built/expr/expr.js");
/// The `liveeq@1` widget (`embed-runtime/src/liveeq`): the frame the reader
/// mounts for a `mode=widget` live equation. Not a widget kind an author
/// places, so it has no `runtime.json`; it ships when an equation uses it,
/// in the widget island under its ref, or as [`LIVEEQ_ENTRY`] in a folder.
pub(super) const LIVEEQ: &str = include_str!("../../../../embed-runtime/built/liveeq/index.html");
pub(super) const LIVEEQ_REF: &str = "liveeq@1";
pub(super) const LIVEEQ_ENTRY: &str = "equations/index.html";
/// The Maleficium mark (re-authored as SVG from the CC0 `maleficium-mark.pdf`).
const MARK: &str = include_str!("../../../../embed-runtime/reader/mark.svg");
/// Where the "Made with Maleficium" colophon links, like `\mlHome`.
const HOME: &str = "https://github.com/WahahaYes/maleficium";

/// The author's head defaults (`\\maleficiumlanguage`,
/// `\\maleficiumdescription`, `\\maleficiumcanonical`), already checked:
/// written right after `</title>`, where a host adds its own tags.
pub(super) struct Head {
    /// `<html lang>`: a checked language tag, `en` when the paper names none.
    pub language: String,
    /// `<meta name="description">`: the author's text, else the abstract.
    pub description: Option<String>,
    /// `<link rel="canonical">`: an absolute http or https url.
    pub canonical: Option<String>,
}

pub(super) struct Reader<'a> {
    pub title: &'a str,
    pub head: &'a Head,
    pub folder: bool,
    /// The sanitized `<article>`, mount units in place.
    pub article: &'a str,
    /// The article column width (`paper.reader.measure`): a closed token,
    /// rendered as a `data-measure` override of the theme's `--m-measure`.
    pub measure: Measure,
    /// Whether the page opens with the version-of-record line and its PDF
    /// download link.
    pub pdf_note: bool,
    /// The pdf bytes of a single-file bundle (a folder links `paper.pdf`).
    pub pdf: Option<&'a [u8]>,
    /// The `<script type="application/json">` islands the page reads.
    pub islands: &'a str,
    /// Every frame origin a widget declared, sorted and deduplicated.
    pub frames: &'a [String],
    /// The video player origins the reader frames over widgets that ask
    /// (`player-open`), sorted.
    pub players: &'a [&'a str],
    /// Whether a live custom widget declares `capabilities.wasm`.
    pub wasm: bool,
    /// The paper's theme, and its CSS ([`crate::theme::Theme::css`]): the
    /// page is styled by the one and hands the other's values to every
    /// widget, so chrome and widgets agree.
    pub theme: &'a crate::theme::Theme,
    pub theme_css: &'a str,
    /// Widgets with their own plate (`plate=`): id to the theme they get
    /// (`{light, dark}` tokens), handed to them instead of the paper's.
    pub plates: &'a serde_json::Map<String, serde_json::Value>,
    /// The author's checked reader stylesheet ([`crate::reader_style`]),
    /// written after the reader's own so it wins at equal specificity.
    pub author_css: &'a str,
    /// Whether the page carries the formula interpreter: the manifest lists
    /// live equations or document params (it formats their values as the
    /// PDF does).
    pub expr: bool,
    /// Whether a live widget gets kit modules: the reader then mounts it
    /// from a document it has spliced them into (`srcdoc`), in a folder
    /// too.
    pub kit: bool,
}

/// The reader page's policy. A single-file widget is a `srcdoc` document,
/// which inherits this policy, so a frame it embeds must pass the reader's
/// `frame-src` as well as its own: that directive is exactly the union of
/// the declared frame origins, and absent (`default-src 'none'`) when none
/// is declared. WebAssembly inherits the same way: when a live widget
/// declares `capabilities.wasm`, the reader's `script-src` carries
/// `'wasm-unsafe-eval'` too, or the inherited policy blocks the compile
/// the widget's own policy allows. Each widget's own policy still names
/// only its declaration, and `reader.js` mounts each widget inside a
/// wrapper document whose `frame-src` names only that widget's, so a widget
/// cannot navigate its own frame to another widget's origin. A folder
/// widget is a document of its own and does not inherit, so the
/// folder reader stays `frame-src 'self'` with no token, unless a widget
/// gets kit modules: the reader then srcdocs it like a single file, and the
/// folder reader's policy carries what such a widget inherits (media and
/// the token). Its frame origins stay `'self'`: only a runtime widget gets
/// the kit, and a runtime declares none.
pub(super) fn policy(folder: bool, frames: &[String], wasm: bool, kit: bool) -> String {
    if folder && !kit {
        return fold::FOLDER_READER_POLICY.to_string();
    }
    let mut policy = if folder {
        fold::FOLDER_READER_POLICY.replace("font-src", "media-src data: blob:; font-src")
    } else {
        fold::SINGLE_FILE_READER_POLICY.to_string()
    };
    if wasm {
        policy = policy.replace(
            "'unsafe-inline'; style-src",
            "'unsafe-inline' 'wasm-unsafe-eval'; style-src",
        );
    }
    if frames.is_empty() || folder {
        return policy;
    }
    format!("{}; frame-src {}", policy, frames.join(" "))
}

/// `policy` with the video players the reader itself frames added to its
/// `frame-src`, or a `frame-src` of them when it has none.
fn with_players(policy: String, players: &[&str]) -> String {
    if players.is_empty() {
        return policy;
    }
    let players = players.join(" ");
    let mut parts: Vec<String> = policy.split("; ").map(str::to_string).collect();
    match parts.iter_mut().find(|d| d.starts_with("frame-src ")) {
        Some(d) => *d = format!("{d} {players}"),
        None => parts.push(format!("frame-src {players}")),
    }
    parts.join("; ")
}

pub(super) fn render(r: &Reader) -> String {
    let policy = with_players(policy(r.folder, r.frames, r.wasm, r.kit), r.players);
    let href = match r.pdf {
        Some(b) if !r.folder => format!(
            "data:application/pdf;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(b)
        ),
        _ => "paper.pdf".to_string(),
    };
    let mut page = String::new();
    page.push_str(&format!(
        "<!doctype html><html lang=\"{}\"><head><title>",
        fold::attr(&r.head.language)
    ));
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
    // Only a non-default measure rides along, as its closed token (the
    // widths live in reader.css): `default` is the theme's 68ch.
    if r.measure.width().is_some() {
        page.push_str(&format!(" data-measure=\"{}\"", r.measure.token()));
    }
    page.push_str("><main>");
    page.push_str("<noscript><p class=\"note\">Scripts are off, so the interactive figures show their posters.</p></noscript>");
    if r.pdf_note {
        page.push_str(&format!(
            "<p class=\"m-version\"><a id=\"pdf-link\" href=\"{href}\" download=\"paper.pdf\">paper.pdf</a> is the version of record.</p>"
        ));
    } else if !r.folder {
        // A single file carries the PDF only in this link, so it stays as a
        // hidden download target when the line is off.
        page.push_str(&format!(
            "<a id=\"pdf-link\" href=\"{href}\" download=\"paper.pdf\" hidden></a>"
        ));
    }
    page.push_str(r.article);
    // The colophon mirrors the PDF footer mark. It ends the paper, inside
    // main, so a host's chrome after main follows it; it holds in every
    // profile and prints.
    let mark = base64::engine::general_purpose::STANDARD.encode(MARK);
    page.push_str(&format!(
        "<footer class=\"m-colophon\"><a class=\"m-made-with\" href=\"{HOME}\" target=\"_blank\" rel=\"noopener noreferrer\"><img class=\"m-mark\" alt=\"Maleficium\" src=\"data:image/svg+xml;base64,{mark}\"><span class=\"m-made-with-text\">Made with Maleficium</span></a></footer>"
    ));
    page.push_str("</main>");
    page.push_str(r.islands);
    let mut theme = r.theme.json();
    if !r.plates.is_empty() {
        theme["plates"] = serde_json::Value::Object(r.plates.clone());
    }
    page.push_str(&super::island("mfw-theme", &theme));
    let js = JS.replace("__FOLDER__", if r.folder { "true" } else { "false" });
    if r.expr {
        page.push_str(&format!("<script>{EXPR}</script>"));
    }
    page.push_str(&format!("<script>{js}</script></body></html>\n"));
    fold::with_policy(&page, &policy)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ARTICLE: &str = "<article class=\"ltx_document\"><h1 class=\"ltx_title ltx_title_document\">T</h1><figure id=\"fig-a\" data-widget=\"fig-a\" data-type=\"model\" style=\"--ar:2.00 / 1.00\"><div class=\"frame\"><img class=\"poster\" src=\"assets/aa.png\" alt=\"A\"></div><figcaption>A</figcaption></figure></article>";

    fn page(folder: bool) -> String {
        page_with(folder, Measure::Default, true)
    }

    fn page_wasm(folder: bool, wasm: bool) -> String {
        let theme = crate::theme::Theme::house();
        render(&Reader {
            title: "T & <title>",
            head: &no_head(),
            folder,
            article: ARTICLE,
            measure: Measure::Default,
            pdf_note: true,
            pdf: if folder { None } else { Some(b"%PDF-1.4 x") },
            islands: "<script type=\"application/json\" id=\"mfw-manifest\">{}</script>",
            frames: &[],
            players: &[],
            wasm,
            theme: &theme,
            theme_css: &theme.css().unwrap(),
            author_css: "",
            expr: false,
            plates: &serde_json::Map::new(),
            kit: false,
        })
    }

    fn no_head() -> Head {
        Head {
            language: "en".into(),
            description: None,
            canonical: None,
        }
    }

    fn page_with(folder: bool, measure: Measure, pdf_note: bool) -> String {
        page_head(folder, measure, pdf_note, &no_head())
    }

    fn page_head(folder: bool, measure: Measure, pdf_note: bool, head: &Head) -> String {
        let theme = crate::theme::Theme::house();
        render(&Reader {
            title: "T & <title>",
            head,
            folder,
            article: ARTICLE,
            measure,
            pdf_note,
            pdf: if folder { None } else { Some(b"%PDF-1.4 x") },
            islands: "<script type=\"application/json\" id=\"mfw-manifest\">{}</script>",
            frames: &[],
            players: &[],
            wasm: false,
            theme: &theme,
            theme_css: &theme.css().unwrap(),
            author_css: "",
            expr: false,
            plates: &serde_json::Map::new(),
            kit: false,
        })
    }

    #[test]
    fn the_author_stylesheet_comes_after_the_reader_rules() {
        let theme = crate::theme::Theme::house();
        let theme_css = theme.css().unwrap();
        let page = render(&Reader {
            title: "T",
            head: &no_head(),
            folder: false,
            article: ARTICLE,
            measure: Measure::Default,
            pdf_note: true,
            pdf: Some(b"%PDF-1.4 x"),
            islands: "",
            frames: &[],
            players: &[],
            wasm: false,
            theme: &theme,
            theme_css: &theme_css,
            author_css: ".m-reader .ltx_title_document{border-bottom:2px solid red}",
            expr: false,
            plates: &serde_json::Map::new(),
            kit: false,
        });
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
            let h = page_with(false, measure, true);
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
    fn the_pdf_note_flag_drops_the_version_of_record_line() {
        let shown = page(false);
        assert!(shown.contains("<p class=\"m-version\">"));
        assert!(shown.contains("is the version of record."));
        // A folder bundle keeps paper.pdf on disk, so no link stands in for
        // the line; a single file carries the PDF only in the link and keeps
        // it, hidden, so the PDF still ships.
        let folder = page_with(true, Measure::Default, false);
        assert!(!folder.contains("<p class=\"m-version\">"));
        assert!(!folder.contains("is the version of record."));
        assert!(!folder.contains("id=\"pdf-link\""));
        let single = page_with(false, Measure::Default, false);
        assert!(!single.contains("<p class=\"m-version\">"));
        assert!(!single.contains("is the version of record."));
        assert!(single.contains("<a id=\"pdf-link\" href=\"data:application/pdf;base64,"));
        assert!(single.contains("download=\"paper.pdf\" hidden></a>"));
        assert_eq!(single.matches("data:application/pdf").count(), 1);
        for h in [&folder, &single] {
            assert!(h.contains(ARTICLE), "the article still renders");
        }
    }

    #[test]
    fn the_page_is_the_article_with_the_pdf_offered_and_not_embedded() {
        for folder in [false, true] {
            let h = page(folder);
            let main = &h[h.find("<main>").unwrap()..h.find("</main>").unwrap()];
            assert!(main.contains(ARTICLE), "the article goes in as given");
            assert!(h.contains("<title>T &amp; &lt;title&gt;</title>"));
            // A browser reads a page with no charset in its head as
            // windows-1252 and the math turns to mojibake; the wrapper markup
            // the script carries names one, which must not count.
            let head = &h[..h.find("</head>").unwrap()];
            assert!(head.contains("<meta charset=\"utf-8\">"), "{head}");
            assert!(main.find("id=\"pdf-link\"").unwrap() < main.find("<article").unwrap());
            assert!(h.contains("<noscript>"));
            for gone in ["<object", "id=\"pdf\"", "id=\"widgets\"", "<embed"] {
                assert!(!h.contains(gone), "{gone}");
            }
        }
    }

    #[test]
    fn widget_frames_are_sandboxed_to_scripts_only() {
        let h = page(false);
        assert!(h.contains("setAttribute('sandbox', 'allow-scripts')"));
        // The one frame with an origin is a video player the page makes.
        assert_eq!(h.matches("allow-same-origin").count(), 1);
        assert!(h.contains(
            "f.className = 'm-player';\n    f.setAttribute('title', w.alt || 'Video');\n    f.setAttribute('sandbox', 'allow-scripts allow-same-origin allow-popups allow-presentation');"
        ));
        let (markup, script) = h.split_once("<script>").unwrap();
        assert!(
            !markup.contains("<iframe"),
            "frames are made by the page's own script, after its listener"
        );
        // A single-file widget's wrapper frames it with the same sandbox and
        // names only its own frame origins.
        assert!(
            script.contains("<iframe sandbox=\"allow-scripts\" referrerpolicy=\"no-referrer\"")
        );
        assert!(script.contains("var WRAP_DIRECTIVE = 'frame-src';"));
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
            // 3. The version note, which a host may remove.
            assert!(h.contains("<p class=\"m-version\">"), "{folder}");
            // 4. The policy is first in head and allows inline styles, so a
            // host's <style> keeps working (JSON-LD is data, never run).
            assert!(
                after_head.starts_with("<meta http-equiv=\"Content-Security-Policy\""),
                "{folder}: {after_head}"
            );
            let policy = fold::policy_of(&h);
            let style = &policy[policy.find("style-src ").unwrap()..];
            assert!(
                style[..style.find(';').unwrap_or(style.len())].contains("'unsafe-inline'"),
                "{folder}: {policy}"
            );
        }
    }

    #[test]
    fn the_author_head_defaults_follow_the_title_escaped() {
        let head = Head {
            language: "pt-BR".into(),
            description: Some("Gaze \"picks\" <objects> & more".into()),
            canonical: Some("https://example.org/posts/gaze/?a=1&b=2".into()),
        };
        for folder in [false, true] {
            let h = page_head(folder, Measure::Default, true, &head);
            assert!(
                h.starts_with("<!doctype html><html lang=\"pt-BR\"><head>"),
                "{folder}"
            );
            assert!(
                h.contains("</title><meta name=\"description\" content=\"Gaze &quot;picks&quot; &lt;objects&gt; &amp; more\"><link rel=\"canonical\" href=\"https://example.org/posts/gaze/?a=1&amp;b=2\"><meta name=\"viewport\""),
                "{folder}: {h}"
            );
            let after_head = &h[h.find("<head>").unwrap() + "<head>".len()..];
            assert!(after_head.starts_with("<meta http-equiv=\"Content-Security-Policy\""));
            assert_eq!(h.matches("<title>").count(), 1);
        }
        // With none set, the head holds neither tag.
        let bare = page(true);
        assert!(!bare.contains("name=\"description\"") && !bare.contains("rel=\"canonical\""));
    }

    #[test]
    fn the_reader_policy_is_the_first_element_and_matches_the_profile() {
        let single = page(false);
        let folder = page(true);
        for h in [&single, &folder] {
            assert!(h.starts_with("<!doctype html><html lang=\"en\"><head><meta http-equiv=\"Content-Security-Policy\""));
        }
        assert!(single.contains(&format!("content=\"{}\"", fold::SINGLE_FILE_READER_POLICY)));
        assert!(folder.contains(&format!("content=\"{}\"", fold::FOLDER_READER_POLICY)));
        assert!(!fold::policy_of(&single).contains("frame-src"));
        assert!(fold::policy_of(&folder).contains("frame-src 'self'"));
        assert!(single.contains("default-src 'none'") && single.contains("connect-src 'none'"));
        assert!(single.contains("object-src 'none'") && folder.contains("object-src 'none'"));
    }

    #[test]
    fn the_single_file_frame_src_is_exactly_the_declared_union() {
        let frames = [
            "https://a.org".to_string(),
            "https://b.org:8443".to_string(),
        ];
        assert_eq!(
            policy(false, &[], false, false),
            fold::SINGLE_FILE_READER_POLICY
        );
        let p = policy(false, &frames, false, false);
        assert!(p.starts_with(fold::SINGLE_FILE_READER_POLICY));
        assert!(p.ends_with("; frame-src https://a.org https://b.org:8443"));
        assert_eq!(p.matches("frame-src").count(), 1);
        // A folder widget is its own document: the reader adds nothing.
        assert_eq!(
            policy(true, &frames, false, false),
            fold::FOLDER_READER_POLICY
        );
        assert_eq!(
            policy(true, &frames, true, false),
            fold::FOLDER_READER_POLICY
        );
    }

    #[test]
    fn the_reader_may_frame_the_video_players_its_widgets_declare() {
        let yt = ["https://www.youtube-nocookie.com"];
        assert_eq!(
            with_players(fold::FOLDER_READER_POLICY.to_string(), &yt),
            fold::FOLDER_READER_POLICY.replace(
                "frame-src 'self'",
                "frame-src 'self' https://www.youtube-nocookie.com"
            )
        );
        let frames = ["https://a.org".to_string()];
        assert!(
            with_players(policy(false, &frames, false, false), &yt)
                .ends_with("; frame-src https://a.org https://www.youtube-nocookie.com")
        );
        assert_eq!(
            with_players(fold::SINGLE_FILE_READER_POLICY.to_string(), &yt),
            format!(
                "{}; frame-src https://www.youtube-nocookie.com",
                fold::SINGLE_FILE_READER_POLICY
            )
        );
        assert_eq!(
            with_players(fold::SINGLE_FILE_READER_POLICY.to_string(), &[]),
            fold::SINGLE_FILE_READER_POLICY
        );
    }

    #[test]
    fn the_single_file_reader_carries_the_token_only_for_a_live_wasm_widget() {
        // No declaring widget: the profile policy, byte for byte.
        assert!(!policy(false, &[], false, false).contains("wasm-unsafe-eval"));
        assert!(!fold::policy_of(&page_wasm(false, false)).contains("wasm-unsafe-eval"));
        // A live declaring widget: script-src widens, nothing else moves.
        let p = policy(false, &[], true, false);
        assert!(
            p.contains("script-src 'unsafe-inline' 'wasm-unsafe-eval';"),
            "{p}"
        );
        assert_eq!(p.matches("wasm-unsafe-eval").count(), 1);
        assert!(p.starts_with(&policy(false, &[], false, false).replace(
            "script-src 'unsafe-inline';",
            "script-src 'unsafe-inline' 'wasm-unsafe-eval';"
        )));
        let h = page_wasm(false, true);
        assert_eq!(fold::policy_of(&h).matches("wasm-unsafe-eval").count(), 1);
        // The token and the frame-src union compose.
        let frames = ["https://a.org".to_string()];
        let q = policy(false, &frames, true, false);
        assert!(
            q.contains("'wasm-unsafe-eval'") && q.ends_with("; frame-src https://a.org"),
            "{q}"
        );
    }

    #[test]
    fn single_file_carries_the_pdf_once_and_folder_links_it() {
        let single = page(false);
        assert!(single.contains("id=\"pdf-link\" href=\"data:application/pdf;base64,"));
        assert_eq!(single.matches("data:application/pdf").count(), 1);
        let folder = page(true);
        assert!(folder.contains("id=\"pdf-link\" href=\"paper.pdf\" download=\"paper.pdf\""));
        assert!(
            folder.contains("file:"),
            "the unsupported-over-file message is in the script"
        );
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
    fn figures_go_live_on_painted_not_on_init() {
        let h = page(false);
        // The init send only marks loading; the widget's painted report
        // swaps the poster for the frame, so a screenshot never catches a
        // mounted-but-blank widget.
        assert!(h.contains("rec.fig.setAttribute('data-state', 'loading')"));
        assert!(h.contains("d.state === 'loaded'"));
        assert!(
            !h.contains("rec.fig.classList.add('live')"),
            "live is set on the loaded report, never on the init send"
        );
    }

    #[test]
    fn widgets_mount_when_near_the_screen_and_visible_never_when_held_back() {
        let h = page(false);
        assert!(h.contains("new IntersectionObserver("));
        assert!(h.contains("document.visibilityState === 'hidden'"));
        assert!(h.contains("fig.getAttribute('data-approval') === 'required'"));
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
        // reader.js reads the island; it no longer scrapes computed styles.
        assert!(h.contains("island('mfw-theme')"));
        assert!(!h.contains("getPropertyValue"));
    }
}
