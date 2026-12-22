use super::*;

/// A bundle as the fold receives it: files by path, read once.
fn files(pairs: &[(&str, &[u8])]) -> BTreeMap<String, Vec<u8>> {
    pairs
        .iter()
        .map(|(p, b)| (p.to_string(), b.to_vec()))
        .collect()
}

fn fold(f: &BTreeMap<String, Vec<u8>>) -> Folded {
    fold_bundle(f).unwrap()
}

#[test]
fn scripts_styles_and_images_are_inlined_and_files_nothing_read_are_listed() {
    let f = fold(&files(&[
        (
            "index.html",
            br#"<!doctype html><html><head><title>t</title>
<link rel="stylesheet" href="css/a.css"><script src="js/app.js" defer></script></head>
<body><img src="img/p.png" alt="p"/><video poster='img/p.png' src="v.mp4"></video></body></html>"#,
        ),
        ("css/a.css", b"body{background:url(../img/p.png)}"),
        ("js/app.js", b"document.title='</script>x';"),
        ("img/p.png", b"\x89PNG"),
        ("data/extra.json", b"{}"),
    ]));
    assert!(!f.html.contains("href=\"css/a.css\""));
    assert!(!f.html.contains("src=\"js/app.js\""));
    assert!(
        f.html
            .contains("<style>body{background:url(\"data:image/png;base64,"),
        "{}",
        f.html
    );
    assert!(
        f.html.contains("<\\/script>x"),
        "script content cannot close its element"
    );
    assert!(
        f.html.contains("<script defer>"),
        "other attributes survive: {}",
        f.html
    );
    assert!(
        f.html
            .contains("<img alt=\"p\" src=\"data:image/png;base64,"),
        "{}",
        f.html
    );
    assert!(f.html.contains("poster=\"data:image/png"));
    assert_eq!(
        f.unfolded,
        ["data/extra.json"],
        "v.mp4 is not a file, so it is not listed"
    );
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
        let f = fold(&files(&[("index.html", page.as_bytes())]));
        let own = f
            .html
            .strip_prefix("<!doctype html><meta charset=\"utf-8\"><script>")
            .and_then(|rest| rest.strip_prefix(WIDGET_FRAME))
            .and_then(|rest| rest.strip_prefix("</script>"));
        assert_eq!(own, Some(page), "the page follows as written");
    }
    assert!(!WIDGET_FRAME.contains("</script"));
}

#[test]
fn nothing_outside_the_given_files_is_read() {
    let f = fold(&files(&[(
        "index.html",
        b"<script src=\"../secret.js\"></script><img src=\"/etc/hostname\"><img src=\"sub/../../x.png\">",
    )]));
    assert!(
        f.html.contains("src=\"../secret.js\""),
        "left as written, not inlined"
    );
    assert!(!f.html.contains("base64,"));
    assert_eq!(join("", "../x"), None);
    assert_eq!(join("a", "../b/./c.js"), Some("b/c.js".into()));
    assert_eq!(join("", "/etc/hostname"), None);
    assert_eq!(join("", "C:/x"), None);
    let e = fold_bundle(&files(&[("other.html", b"x")])).unwrap_err();
    assert!(e.contains("no index.html"), "{e}");
    let e = fold_bundle(&files(&[("index.html", b"\xff")])).unwrap_err();
    assert!(e.contains("not UTF-8"), "{e}");
}

#[test]
fn a_web_address_stays_as_written_and_module_imports_are_reported() {
    let f = fold(&files(&[
        (
            "index.html",
            b"<script src=\"https://cdn.example.org/x.js\"></script><script type=\"module\" src=\"m.js\"></script><style>@import 'x.css';</style>",
        ),
        ("m.js", b"import {a} from './a.js'; a();"),
    ]));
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
}

#[test]
fn text_and_attribute_escapes_cover_markup_characters() {
    assert_eq!(text("a<b>&"), "a&lt;b&gt;&amp;");
    assert_eq!(attr("a\"<b>&"), "a&quot;&lt;b&gt;&amp;");
    assert_eq!(percent_decode("a%20b%zz%"), "a b%zz%");
    assert_eq!(mime_for("models/mesh.v2.GLB"), "model/gltf-binary");
    assert_eq!(mime_for("glb"), "application/octet-stream");
}
