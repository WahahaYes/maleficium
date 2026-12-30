//! Exports: the PDF, a zip of the sources, and the page.

use std::fs;
use std::path::Path;

use serde_json::{Value as Json, json};

use crate::{ENDLESS, PACKAGE, PAPER, PICTURE, World, all_in, running};

/// Exports the page of `main.tex` to `dest`, over an earlier one, and returns the
/// outcome.
#[track_caller]
fn export_page(w: &World, dest: &Path) -> Json {
    let export = json!({ "mainRel": "main.tex", "dest": dest, "overwrite": true });
    w.window.outcome(&w.window.call("exportBundle", export))
}

#[test]
fn an_export_replaces_what_is_there_only_after_a_yes() {
    let w = World::new(&[("main.tex", PAPER)]);
    w.window.compile("main.tex");
    let beside = |name: &str| w.folder.path().join(name);
    export_page(&w, &beside("page"));
    for file in ["paper.pdf", "paper.zip", "page/earlier.txt"] {
        fs::write(beside(file), "earlier").unwrap();
    }
    fs::create_dir(beside("folder")).unwrap();
    fs::write(beside("folder/notes.txt"), "the author's").unwrap();

    for (op, name, earlier) in [
        ("exportPdf", "paper.pdf", "paper.pdf"),
        ("exportZip", "paper.zip", "paper.zip"),
        ("exportBundle", "page", "page/earlier.txt"),
    ] {
        let to = |dest: &Path, overwrite: bool| match op {
            "exportZip" => json!({ "dest": dest, "overwrite": overwrite }),
            _ => json!({ "mainRel": "main.tex", "dest": dest, "overwrite": overwrite }),
        };
        let asked = w.window.call(op, to(&beside(name), false));
        let there = asked["taken"].as_str().unwrap_or_default();
        assert!(there.ends_with(name), "{op}: {asked}");
        let why = w.window.refused(op, to(&w.project.join(name), true));
        assert!(why.contains("inside the project"), "{op}: {why}");
        assert_eq!(w.on_disk()[earlier], "earlier", "{op}");

        let done = w.window.call(op, to(&beside(name), true));
        if op == "exportBundle" {
            w.window.succeeded(&done);
        }
        let now = w.on_disk();
        assert_ne!(
            now.get(earlier).map(String::as_str),
            Some("earlier"),
            "{op}"
        );
    }

    let to_folder = json!({ "mainRel": "main.tex", "dest": beside("folder"), "overwrite": true });
    let why = w.window.refused("exportBundle", to_folder);
    assert!(why.contains("not empty"), "{why}");
    assert_eq!(w.on_disk()["folder/notes.txt"], "the author's");
}

#[test]
fn a_failed_page_export_keeps_the_earlier_page() {
    let main = r"\documentclass{article}\usepackage{maleficium-interactive}
        \begin{document}\interactive[alt=A]{paper.pdf/}\end{document}";
    let w = World::new(&[("main.tex", PAPER), ("maleficium-interactive.sty", PACKAGE)]);
    let page = w.folder.path().join("page");
    w.window.compile("main.tex");
    assert_eq!(export_page(&w, &page)["status"], "success");

    // Fails late: the folder's page would go where the page has its PDF.
    w.write("paper.pdf/index.html", "<!doctype html>");
    w.write("main.tex", main);
    w.window.compile("main.tex");
    let before = w.on_disk();
    let failed = export_page(&w, &page);

    assert_eq!(failed["status"], "failed", "{failed}");
    assert_eq!(w.on_disk(), before);
}

#[test]
fn the_exported_pdf_is_the_last_good_one_and_says_when_it_is_old() {
    let w = World::new(&[("main.tex", PAPER)]);
    let dest = w.folder.path().join("paper.pdf");
    let export = json!({ "mainRel": "main.tex", "dest": dest, "overwrite": true });
    w.window.compile("main.tex");
    let pdf = w.window.pdf("main.tex");

    let exported = w.window.call("exportPdf", export.clone());
    assert_eq!(exported["warning"], Json::Null, "{exported}");
    assert!(fs::read(&dest).unwrap() == pdf, "it is another PDF");

    w.write("main.tex", r"\documentclass{article}\begin{document}\wrong");
    assert_eq!(w.window.compile("main.tex")["status"], "failed");
    let exported = w.window.call("exportPdf", export);
    assert!(exported["warning"].is_string(), "{exported}");
    assert!(fs::read(&dest).unwrap() == pdf, "it is another PDF");
}

#[test]
fn the_exported_pdf_is_old_after_a_failed_install_too() {
    let mut w = World::new(&[("main.tex", PAPER)]);
    w.window.compile("main.tex");
    // Nothing can be installed without an engine.
    w.engine.tex = w.folder.path().join("tex/none");
    w.engine.exe = Some(w.folder.path().join("none"));
    w.restart();
    assert_eq!(w.window.compile("main.tex")["status"], "failed");

    let dest = w.folder.path().join("paper.pdf");
    let export = json!({ "mainRel": "main.tex", "dest": dest, "overwrite": false });
    let exported = w.window.call("exportPdf", export);
    assert!(exported["warning"].is_string(), "{exported}");
}

#[test]
fn an_export_asked_for_after_a_compile_has_its_pdf() {
    let w = World::new(&[("main.tex", PAPER)]);
    w.window.compile("main.tex");
    let page = w.folder.path().join("page");
    let export = json!({ "mainRel": "main.tex", "dest": page, "overwrite": true });

    w.write("main.tex", ENDLESS);
    let endless = running(&w);
    w.window.call("exportBundle", export.clone());
    w.write("main.tex", &PAPER.replace("Hello", "Later"));
    let main = json!({ "mainRel": "main.tex" });
    let compiled = w.window.call("compileStart", main);
    let exported = w.window.call("exportBundle", export);
    w.window.call("jobCancel", json!({ "job": endless["job"] }));

    w.window.succeeded(&compiled);
    w.window.succeeded(&exported);
    let pdf = fs::read(page.join("paper.pdf")).unwrap();
    assert!(pdf == w.window.pdf("main.tex"), "it is an earlier PDF");
}

#[test]
fn a_zip_holds_the_sources_and_nothing_else() {
    let w = World::new(&[
        ("main.tex", PAPER),
        ("parts/data.csv", "1,2"),
        ("notes.xyz", "of a kind the app does not know"),
        ("main.aux", r"\relax"),
        (".hidden/config", "secret"),
    ]);
    #[cfg(unix)]
    {
        crate::write(&w.folder.path().join("outside.txt"), "not in the project");
        std::os::unix::fs::symlink("../outside.txt", w.project.join("link.txt")).unwrap();
    }
    w.window.compile("main.tex");

    let dest = w.folder.path().join("paper.zip");
    let export = json!({ "dest": dest, "overwrite": false });
    let exported = w.window.call("exportZip", export);

    let sources = ["main.tex", "notes.xyz", "parts/data.csv"];
    assert_eq!(exported["files"], json!(sources));
    // The zip is not compressed.
    let zip = String::from_utf8_lossy(&fs::read(dest).unwrap()).into_owned();
    for rel in sources {
        assert!(
            zip.contains(&format!("{rel}{}", w.read(rel))),
            "{rel}: {zip}"
        );
    }
    for left_out in [r"\relax", "secret", "not in the project"] {
        assert!(!zip.contains(left_out), "{left_out}: {zip}");
    }
}

#[test]
fn a_page_export_names_what_it_lost() {
    // Only the engine that makes the PDF has `\XeTeXversion`.
    let main = r"\documentclass{article}\usepackage{graphicx,maleficium-interactive}
        \ifdefined\XeTeXversion\newcommand{\onlyinpdf}{}\fi
        \begin{document}\includegraphics{plot.png} \includegraphics{notes.png} \onlyinpdf
        \newsavebox{\twice}\sbox{\twice}{\interactive[id=boxed]{widget/}}
        \usebox{\twice} \usebox{\twice}\end{document}";
    let w = World::new(&[
        ("main.tex", main),
        ("maleficium-interactive.sty", PACKAGE),
        ("widget/index.html", "<!doctype html><p>A widget</p>"),
    ]);
    fs::write(w.project.join("plot.png"), PICTURE).unwrap();
    fs::write(w.project.join("notes.png"), PICTURE).unwrap();
    let page = w.folder.path().join("page");
    let compiled = w.window.compile("main.tex");
    assert_eq!(compiled["status"], "success", "{compiled}");
    fs::remove_file(w.project.join("plot.png")).unwrap();
    w.write("notes.png", "a private note");

    let exported = export_page(&w, &page);

    let warnings = exported["exported"]["warnings"].as_array().unwrap();
    let html = fs::read_to_string(page.join("index.html")).unwrap();
    for (lost, on_the_page) in [
        ("plot.png", "[Figure not shown: plot.png"),
        ("notes.png", "[Figure not shown: notes.png"),
        (r"\onlyinpdf", r"\onlyinpdf"),
        (
            "places for 2",
            "Interactive figures</h2><figure id=\"boxed\"",
        ),
    ] {
        let names_it = |w: &Json| w["message"].as_str().unwrap().contains(lost);
        let warning = warnings.iter().find(|w| names_it(w));
        let warning = warning.unwrap_or_else(|| panic!("{lost}: {exported}"));
        // Neither lacks a package, so none is asked for.
        let text = warning["message"].as_str().unwrap();
        assert!(!text.contains("package"), "{text}");
        assert!(html.contains(on_the_page), "{lost} is not on the page");
    }
    // Only a picture gets into the folder, whatever a file's name says.
    let is_note = |text: &String| text.contains("private note");
    assert!(!all_in(&page).values().any(is_note));
}

#[test]
fn a_page_keeps_what_its_author_wrote_into_it() {
    let main = r"\documentclass{article}\usepackage{hyperref,own,maleficium-interactive}
        \maleficiumpage{style=look/page.css}
        \begin{document}\own\href{tel:555}{Call}\href{notes.pdf}{Notes}\end{document}";
    let binding = r#"RegisterNamespace("xhtml", "http://www.w3.org/1999/xhtml");
        DefConstructor("\\own", `<ltx:rawhtml><xhtml:b onclick='greet()'>bold</xhtml:b>
          <xhtml:video src='https://out.test/film'/><xhtml:script>greet()</xhtml:script></ltx:rawhtml>`);"#;
    let style = r#"@import "https://out.test/font.css";
        p { background: url(https://out.test/a) } h1 { background: url("dot.png") }
        h2 { background: url(lost.png) } h3::after { content: "</style>" }"#;
    let w = World::new(&[
        ("main.tex", main),
        ("maleficium-interactive.sty", PACKAGE),
        ("own.sty", r"\ProvidesPackage{own}\newcommand\own{}"),
        ("own.sty.rhai", binding),
        ("look/page.css", style),
    ]);
    fs::write(w.project.join("look/dot.png"), PICTURE).unwrap();
    let compiled = w.window.compile("main.tex");
    assert_eq!(compiled["status"], "success", "{compiled}");
    let page = w.folder.path().join("page");

    let exported = export_page(&w, &page);

    let html = fs::read_to_string(page.join("index.html")).unwrap();
    for kept in [
        r#"<b onclick="greet()">bold</b>"#,
        r#"src="https://out.test/film""#,
        "<script>greet()</script>",
        r#"href="tel:555""#,
        r#"<style>@import "https://out.test/font.css";"#,
        "url(https://out.test/a)",
        r#"h1 { background: url("data:image/png;base64,"#,
        r#"content: "<\/style>""#,
    ] {
        assert!(html.contains(kept), "{kept}: {html}");
    }
    // The export has no such file.
    assert!(!html.contains("notes.pdf"), "{html}");
    let warnings = exported["exported"]["warnings"].to_string();
    assert!(warnings.contains("lost.png"), "{warnings}");
}

#[test]
fn the_article_tab_shows_the_page_that_an_export_writes() {
    let main = r"\documentclass{article}\usepackage{graphicx,maleficium-interactive}
        \begin{document}Text. \includegraphics{plot.png}
        \interactive[alt=A]{widget/}\end{document}";
    let w = World::new(&[
        ("main.tex", main),
        ("maleficium-interactive.sty", PACKAGE),
        ("widget/index.html", "<!doctype html><p>A widget</p>"),
    ]);
    fs::write(w.project.join("plot.png"), PICTURE).unwrap();
    w.window.compile("main.tex");
    let page = w.folder.path().join("page");
    export_page(&w, &page);

    let previewed = w.window.preview("main.tex");
    let shown = previewed["exported"]["path"].as_str().unwrap();
    let mut shown = all_in(Path::new(shown).parent().unwrap());

    // By these the tab learns of a newer page.
    shown.remove("version.js");
    let html = shown.get_mut("index.html").unwrap();
    let (before, rest) = html.split_once(" data-version=\"").unwrap();
    let (_, after) = rest.split_once('"').unwrap();
    *html = format!("{before}{after}");

    let exported = all_in(&page);
    assert!(exported.keys().eq(shown.keys()), "{:?}", shown.keys());
    for (name, text) in exported {
        assert!(shown[&name] == text, "{name} differs");
    }
}
