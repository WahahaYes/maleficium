//! Widgets in a paper, their package, and the templates.

use std::fs;

use mfw_service::ClientKind;
use serde_json::json;

use crate::{Client, PACKAGE, PICTURE, World, lists, problems};

const PAGE: &str = "<!doctype html><title>A widget</title>";

/// A project with a widget and a paper that has `body`, on its third line and
/// those after it.
#[track_caller]
fn paper(body: &str) -> World {
    let main = format!(
        "\\documentclass{{article}}\\usepackage{{subcaption,maleficium-interactive}}\n\
         \\begin{{document}}\n{body}\n\\end{{document}}"
    );
    World::new(&[
        ("main.tex", &main),
        ("maleficium-interactive.sty", PACKAGE),
        ("widget/index.html", PAGE),
    ])
}

#[test]
fn a_widget_takes_the_size_it_asks_for_with_a_poster_or_without() {
    let w = paper(
        r"\interactive[height=8cm, width=5cm, alt=A, poster=poster.png]{widget/}

\interactive[height=8cm, width=5cm, alt=B, poster=nosuch.png]{widget/}

After two widgets.

\interactive[height=8cm, width=5cm, alt=C]{widget/}

After three widgets.",
    );
    fs::write(w.project.join("poster.png"), PICTURE).unwrap();

    let compiled = w.window.compile("main.tex");

    assert_eq!(compiled["status"], "success", "{compiled}");
    // A page has room for two.
    assert_eq!(w.window.page("main.tex", 7), 1);
    assert_eq!(w.window.page("main.tex", 11), 2);
    lists(
        &compiled,
        &[
            ("warning main.tex:5", "nosuch.png"),
            ("warning main.tex:9", "poster="),
        ],
    );
}

#[test]
fn a_wrong_option_stops_the_compile_and_names_the_right_ones() {
    for (body, rule) in [
        (
            r"\interactive[colour=red]{widget/}",
            "use poster, width, height, id, alt and options",
        ),
        (r"\interactive[id=Upper]{widget/}", "must match [a-z0-9]"),
        (
            r"\maleficiumpage{colour=red}",
            "use contents, width, pdflink, style, description and language",
        ),
    ] {
        let failed = paper(body).window.compile("main.tex");
        assert_eq!(failed["status"], "failed", "{body}: {failed}");
        let problems = problems(&failed);
        assert!(problems[0].starts_with("error main.tex:3 "), "{problems:?}");
        assert!(problems[0].contains(rule), "{problems:?}");
    }
}

#[test]
fn a_widget_without_alt_and_a_file_its_page_does_not_name_are_warned_of() {
    // The caption package gives a label without a caption a message for a number.
    let w =
        paper(r"\begin{figure}\interactive[poster=poster.png]{widget/}\label{none}\end{figure}");
    fs::write(w.project.join("poster.png"), PICTURE).unwrap();
    w.write("widget/scores.csv", "1,2");

    let compiled = w.window.compile("main.tex");
    lists(&compiled, &[("warning main.tex:3", "alt=")]);

    let previewed = w.window.preview("main.tex");

    let warnings = previewed["exported"]["warnings"].as_array().unwrap();
    let of_files = warnings.iter().find(|w| w["kind"] == "unfolded-files");
    let message = of_files.unwrap()["message"].as_str().unwrap();
    assert!(message.starts_with("widget has files"), "{message}");
    assert!(message.ends_with(": scores.csv"), "{message}");
}

#[test]
fn the_package_is_added_where_it_is_missing_and_never_replaced() {
    let w = paper(r"\interactive[alt=A]{widget/}");
    let package = w.project.join("maleficium-interactive.sty");
    fs::remove_file(&package).unwrap();
    let main = json!({ "mainRel": "main.tex" });

    let failed = w.window.compile("main.tex");
    assert_eq!(failed["missing"]["file"], "maleficium-interactive.sty");
    w.window.call("packageAddInteractive", main.clone());
    assert_eq!(w.window.compile("main.tex")["status"], "success");

    // As the package of an older version writes it.
    let old = PACKAGE.replace("{mfw 2}", "{mfw 1}");
    w.write("maleficium-interactive.sty", &old);
    let why = w.window.refused("packageAddInteractive", main);
    assert!(why.contains("already exists"), "{why}");
    assert!(w.read("maleficium-interactive.sty") == old, "it changed");

    w.window.compile("main.tex");
    let previewed = w.window.preview("main.tex");
    assert_eq!(previewed["status"], "failed", "{previewed}");
    let why = previewed["message"].as_str().unwrap();
    assert!(why.contains("older than the app, replace it"), "{why}");
}

#[test]
fn a_project_made_from_a_template_compiles() {
    let w = World::new(&[("main.tex", "")]);
    let parent = w.folder.path();
    let templates = w.window.call("templateList", json!({}));
    for template in templates.as_array().unwrap() {
        let id = template["id"].as_str().unwrap();

        let create = json!({ "template": id, "parent": parent });
        w.window.call("templateCreate", create);

        let author = Client::new(&w.service, ClientKind::Window, &parent.join(id));
        let compiled = author.outcome(&author.call("compileStart", json!({})));
        assert_eq!(compiled["status"], "success", "{id}: {compiled}");
        let package = parent.join(id).join("maleficium-interactive.sty");
        assert_eq!(fs::read_to_string(package).unwrap(), PACKAGE);
    }

    let before = w.on_disk();
    let create = json!({ "template": "journal", "parent": parent, "name": "project" });
    let why = w.window.refused("templateCreate", create);
    assert!(why.contains("already exists and is not empty"), "{why}");
    assert_eq!(w.on_disk(), before);
}
