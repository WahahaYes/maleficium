use super::*;

/// The page at `entry` folded over the files of `pairs`.
fn fold_at(entry: &str, pairs: &[(&str, &[u8])]) -> Result<Folded, String> {
    inline(entry, &|path, _| {
        pairs
            .iter()
            .find(|(p, _)| *p == path)
            .map(|(_, bytes)| bytes.to_vec())
            .ok_or(NotRead::Missing)
    })
}

fn fold(pairs: &[(&str, &[u8])]) -> Folded {
    fold_at(ENTRY, pairs).unwrap()
}

fn listed(paths: &BTreeSet<String>) -> Vec<&str> {
    paths.iter().map(String::as_str).collect()
}

/// The tags the notes say are not closed, of a page with no other note.
fn unclosed(f: &Folded) -> Vec<&str> {
    f.notes
        .iter()
        .map(|n| {
            n.strip_prefix("a ")
                .and_then(|n| n.split_once(" that is not closed"))
        })
        .map(|n| n.expect("only an unclosed tag").0)
        .collect()
}

#[test]
fn scripts_styles_and_images_are_inlined_and_references_to_no_file_are_listed() {
    let f = fold(&[
        (
            "index.html",
            br#"<!doctype html><html><head><title>t</title>
<link rel="stylesheet" href="css/a.css"><script src="js/app.js" defer></script></head>
<body><img src="img/p.png" alt="p > q src=x" srcset="data:image/png;base64,cA== 1x, img/p.png 2x"/><video poster='img/p.png#t' src="v.mp4"></video>
<link hreflang="de" href="img/p.png"><video-player src="v2.mp4"></video-player><script async src="js/app.js"></script><script src="js/app.js"type=text/javascript></script><img src="img/p.png"id="i7"><img x < src="img/p.png"/style></body></html>"#,
        ),
        ("css/a.css", b"\xef\xbb\xbfbody{background:url(../img/p.png)}"),
        ("js/app.js", b"document.title='</script><!--<Script';"),
        ("img/p.png", b"\x89PNG"),
        ("data/extra.json", b"{}"),
    ]);
    assert!(!f.html.contains("href=\"css/a.css\""));
    assert!(!f.html.contains("src=\"js/app.js\""));
    assert!(
        f.html
            .contains("<style>body{background:url(\"data:image/png;base64,"),
        "{}",
        f.html
    );
    for held in [
        // A script's text cannot close its element or hide its closing tag.
        "<script async>document.title='<\\/script>\\x3c!--<Script';</script>",
        // A removed attribute leaves the next one apart from the name.
        "<script type=text/javascript>document",
        "<img id=\"i7\" src=\"data:image/png;base64,iVBORw==\">",
        "<img x < /style src=\"data:image/png;base64,iVBORw==\">",
        // A deferred script waits for the page only while it has an address.
        "<script defer src=\"data:text/javascript;base64,ZG9jdW1",
        "<img alt=\"p > q src=x\" src=\"data:image/png;base64,iVBORw==\">",
        "<video src=\"v.mp4\" poster=\"data:image/png;base64,iVBORw==#t\">",
        "<link hreflang=\"de\" href=\"data:image/png;base64,iVBORw==\">",
        "<video-player src=\"v2.mp4\">",
    ] {
        assert!(f.html.contains(held), "{held}: {}", f.html);
    }
    assert_eq!(f.notes.len(), 1, "{:?}", f.notes);
    assert!(f.notes.iter().any(|n| n.contains("srcset")));
    assert_eq!(
        listed(&f.named),
        ["css/a.css", "img/p.png", "index.html", "js/app.js"]
    );
    assert_eq!(listed(&f.missing), ["v.mp4"]);
}

#[test]
fn the_guard_runs_before_anything_the_author_wrote() {
    // Markup is searched nowhere: a comment may hold a head tag, and a
    // script may come before the page's own head.
    for page in [
        "<!doctype html><html><head><title>t</title></head><body>x</body></html>",
        "<!-- <head> --><script>own()</script><p>x</p>",
        "<script>own()</script><html><head></head><body>x</body></html>",
        "<p>fragment</p>",
    ] {
        let f = fold(&[("index.html", page.as_bytes())]);
        let doc = widget_document(&f.html);
        let own = doc
            .strip_prefix("<!doctype html><meta charset=\"utf-8\"><script>")
            .and_then(|rest| rest.strip_prefix(WIDGET_FRAME))
            .and_then(|rest| rest.strip_prefix("</script>"));
        assert_eq!(own, Some(page), "the page follows as written");
    }
    assert!(!WIDGET_FRAME.contains("</script"));
}

#[test]
fn a_page_names_files_from_its_own_folder_up_to_the_top() {
    let f = fold_at(
        "widgets/w/index.html",
        &[
            (
                "widgets/w/index.html",
                br#"<link rel="stylesheet" href="look/a%20b.css"><link rel="data" id="rows" href="../../data/r.csv?v=1#top"><svg><image href="x"/></svg>"#,
            ),
            ("widgets/w/look/a b.css", b"@font-face{src:url('../../f.ttf?#iefix')}"),
            ("widgets/f.ttf", b"f"),
            ("data/r.csv", b"1,2"),
        ],
    )
    .unwrap();
    assert!(
        f.html
            .contains("src:url(\"data:font/ttf;base64,Zg==#iefix\")"),
        "{}",
        f.html
    );
    assert!(
        f.html
            .contains("<link rel=\"data\" id=\"rows\" href=\"data:text/csv;base64,MSwy#top\">")
    );
    assert!(
        f.html.ends_with("<svg><image href=\"x\"/></svg>"),
        "{}",
        f.html
    );
    assert!(f.missing.is_empty(), "{:?}", f.missing);

    let f = fold(&[(
        "index.html",
        b"<script src=\"../secret.js\"></script><img src=\"/etc/hostname\"><img src=\"sub/../../x.png\">",
    )]);
    assert!(f.html.contains("src=\"../secret.js\""), "left as written");
    assert!(!f.html.contains("base64,"));
    assert_eq!(
        listed(&f.missing),
        ["../secret.js", "/etc/hostname", "sub/../../x.png"]
    );
    assert_eq!(join("", "../x"), None);
    assert_eq!(join("a", "../b/./c.js"), Some("b/c.js".into()));
    assert_eq!(join("", "/etc/hostname"), None);
    assert_eq!(join("", "C:/x"), None);
    let e = fold_at(ENTRY, &[("other.html", b"x")]).unwrap_err();
    assert!(e.contains("no index.html"), "{e}");
    let e = fold_at(ENTRY, &[("index.html", b"\xff")]).unwrap_err();
    assert!(e.contains("not UTF-8"), "{e}");
    // A page and its files are read up to a total, and one named twice
    // counts twice.
    for size in [u64::MAX, MAX_BYTES / 2] {
        let e = inline(ENTRY, &|path, most| match path {
            ENTRY => Ok(b"<img src=a><img src=a>".to_vec()),
            _ => Ok(vec![0; size.min(most) as usize]),
        })
        .unwrap_err();
        assert!(e.contains("larger than 64 MiB"), "{e}");
    }
}

#[test]
fn a_scripts_text_and_a_comment_are_left_as_written() {
    // Markup in a script is text: the author's own, and a library's. So it is
    // in a stylesheet.
    let own = r#"<script>el.innerHTML = "<img src='" + url + "'><link href='p.png'>";</script>"#;
    let comment = "<!-- <script src=\"app.js\"></script> <img src=\"old.png\"> -->";
    let library = br#"<!--
var t = '<style>a{b:url(p.png)}</style><img src="p.png">';"#;
    let css = r#"/* <!-- <script> <img x < src="p.png"/style> */"#;
    let page = format!(
        "{own}{comment}<style>{css}</style><link rel=stylesheet href=a.css><!--><script src=\"app.js\"></script><img src=\"p.png\">"
    );
    // A comment or a script nobody closes runs to the end of the page.
    for (open, tag) in [
        (
            "<!-- <script src=\"app.js\"></script>".repeat(10_000),
            "<!--",
        ),
        (
            "<script src=\"app.js\"> <!-- --> <img src=\"p.png\">".to_string(),
            "<script>",
        ),
    ] {
        let f = fold(&[
            ("index.html", format!("{page}{open}").as_bytes()),
            ("app.js", library),
            ("a.css", css.as_bytes()),
            ("p.png", b"p"),
        ]);
        let library = std::str::from_utf8(library).unwrap();
        let folded = format!(
            "{own}{comment}<style>{css}</style><style>{css}</style><!--><script>{library}</script><img src=\"data:image/png;base64,cA==\">"
        );
        assert_eq!(f.html.strip_suffix(&open), Some(&*folded));
        assert!(f.missing.is_empty(), "{:?}", f.missing);
        assert_eq!(unclosed(&f), [tag]);
    }
    let title = b"<title>The <style> element</title><img src=\"p.png\">";
    assert_eq!(unclosed(&fold(&[("index.html", title)])), ["<style>"]);
}

#[test]
fn an_address_stays_as_written_and_module_imports_are_reported() {
    let page = b"<script src=\"https://cdn.example.org/x.js\"></script><img src=\"//cdn.example.org/a.png\" srcset=\"https://cdn.example.org/b.png 2x\"><img src=\"data:image/png;base64,cA==\"><script type=\"module\" src=\"m.js\"></script><style>@import 'x.css';a{fill:url(#g)}</style>";
    let remote = String::from_utf8_lossy(page).replace("'x.css'", "url(//cdn.example.org/x.css)");
    let f = fold(&[
        ("index.html", remote.as_bytes()),
        (
            "m.js",
            b"import {a} from 'https://cdn.example.org/a.js'; import 'three';",
        ),
    ]);
    assert!(f.notes.is_empty(), "these load: {:?}", f.notes);
    let f = fold(&[
        ("index.html", page),
        ("m.js", b"import {a} from './a.js'; a();"),
    ]);
    assert!(
        f.notes.iter().any(|n| n.contains("imports")),
        "{:?}",
        f.notes
    );
    assert!(
        f.notes.iter().any(|n| n.contains("@import")),
        "{:?}",
        f.notes
    );
    assert!(f.html.contains("src=\"https://cdn.example.org/x.js\""));
    assert!(f.html.contains("src=\"//cdn.example.org/a.png\""));
    assert!(f.html.contains("url(#g)"));
    assert!(f.missing.is_empty(), "{:?}", f.missing);
}

#[test]
fn text_and_attribute_escapes_cover_markup_characters() {
    assert_eq!(text("a<b>&"), "a&lt;b&gt;&amp;");
    assert_eq!(attr("a\"<b>&"), "a&quot;&lt;b&gt;&amp;");
    assert_eq!(percent_decode("a%20b%zz%"), "a b%zz%");
    assert_eq!(percent_decode("a%2Ecs%76"), "a.csv");
    for (path, metadata) in [
        ("fonts/OFL.txt", true),
        ("vendor/d3.LICENSE", true),
        ("LICENSE-MIT", true),
        ("licence.txt", true),
        ("Readme.md", true),
        ("index.html", false),
        ("data/licences.csv", false),
    ] {
        assert_eq!(is_metadata(path), metadata, "{path}");
    }
    assert_eq!(mime_for("models/mesh.v2.GLB"), "model/gltf-binary");
    assert_eq!(mime_for("glb"), "application/octet-stream");
}
