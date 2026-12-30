//! Finding text, the parts of a paper, and the matching place in its PDF.

use serde_json::{Value as Json, json};

use crate::{World, holds};

#[test]
fn a_search_finds_every_match_in_the_text_as_it_is_now() {
    let w = World::new(&[("main.tex", "saved"), ("notes.txt", "a\ncat")]);
    let typed = json!({ "rel": "main.tex", "text": "Cat\né𝒜 cat concat" });
    w.window.call("bufferSync", typed);

    // Columns count from 0, and the letter 𝒜 as two.
    for (query, places) in [
        (
            json!({ "pattern": "cat" }),
            "main.tex 1:0, main.tex 2:4, main.tex 2:11, notes.txt 2:0",
        ),
        (
            json!({ "pattern": "cat", "caseSensitive": true }),
            "main.tex 2:4, main.tex 2:11, notes.txt 2:0",
        ),
        (
            json!({ "pattern": "cat", "wholeWord": true }),
            "main.tex 1:0, main.tex 2:4, notes.txt 2:0",
        ),
        (
            json!({ "pattern": "^c.t$", "regex": true }),
            "main.tex 1:0, notes.txt 2:0",
        ),
        (json!({ "pattern": "saved" }), ""),
    ] {
        let found = w.agent.call("searchText", json!({ "query": query }));
        assert_eq!(places_in(&found), places, "{query}");
    }

    let few = json!({ "query": { "pattern": "cat" }, "max": 2 });
    let found = w.agent.call("searchText", few);
    assert_eq!(places_in(&found), "main.tex 1:0, main.tex 2:4");
    assert_eq!(found["truncated"], 2, "{found}");
}

/// The file, line and column of each match.
fn places_in(found: &Json) -> String {
    let files = found["files"].as_array().unwrap().iter();
    let places = files.flat_map(|file| {
        let hits = file["hits"].as_array().unwrap().iter();
        let rel = file["rel"].as_str().unwrap();
        hits.map(move |hit| format!("{rel} {}:{}", hit["line"], hit["col"]))
    });
    places.collect::<Vec<_>>().join(", ")
}

const SPLIT: &str = r"\documentclass{article}
\newcommand{\cat}{Felis}
\begin{document}
\input{parts/one}
\cat, \ref{sec:one}, \cite{knuth}, \ref{none}
\bibliography{refs}
\end{document}";

/// A paper in three files, one with unsaved text.
#[track_caller]
fn split_paper() -> World {
    let w = World::new(&[
        ("main.tex", SPLIT),
        ("parts/one.tex", ""),
        ("refs.bib", "\n@book{knuth, title={Art}}"),
    ]);
    let typed = "% typed\n\\section{One}\n\\label{sec:one}";
    let typed = json!({ "rel": "parts/one.tex", "text": typed });
    w.window.call("bufferSync", typed);
    w
}

#[test]
fn the_parts_of_a_paper_are_found_in_all_its_files() {
    let w = split_paper();

    let paper = json!({ "mainRel": "main.tex" });
    for (op, params, part) in [
        (
            "outline",
            json!({ "rel": "parts/one.tex" }),
            json!({ "entries": [{ "title": "One", "line": 2 }] }),
        ),
        (
            "fileGraph",
            paper.clone(),
            json!({ "files": [{ "rel": "parts/one.tex", "exists": true }] }),
        ),
        (
            "labelsRefs",
            paper.clone(),
            json!({
                "labels": [{ "key": "sec:one", "rel": "parts/one.tex", "line": 3 }],
                "refs": [{ "key": "none", "rel": "main.tex", "line": 5, "resolved": false }],
            }),
        ),
        (
            "citations",
            paper,
            json!({ "bibFiles": [{ "rel": "refs.bib" }], "cites": [{ "key": "knuth" }] }),
        ),
    ] {
        let found = w.agent.call(op, params);
        assert!(holds(&found, &part), "{op}: {found}\nwanted: {part}");
    }
}

#[test]
fn a_definition_is_found_where_it_is() {
    let w = split_paper();

    for (line, name, definition) in [
        (4, "parts", json!([["parts/one.tex", 1]])),
        (5, "cat", json!([["main.tex", 2]])),
        (5, "sec:one", json!([["parts/one.tex", 3]])),
        (5, "knuth", json!([["refs.bib", 2]])),
        (5, "none", json!([])),
    ] {
        let col = SPLIT.lines().nth(line - 1).unwrap().find(name).unwrap();
        let at = json!({ "rel": "main.tex", "line": line, "col": col, "mainRel": "main.tex" });
        let found = w.window.call("definitionAt", at);
        let found = found["definitions"].as_array().unwrap().iter();
        let found: Json = found.map(|d| json!([d["rel"], d["line"]])).collect();
        assert_eq!(found, definition, "the definition of {name}");
    }
}

#[test]
fn a_place_in_the_source_and_its_place_in_the_pdf_lead_to_each_other() {
    let main = r"\documentclass{article}\begin{document}
        First page.\newpage\input{parts/one}\end{document}";
    let w = World::new(&[
        ("main.tex", main),
        ("parts/one.tex", "Above.\n\nThe place.\n\nBelow."),
    ]);
    let compiled = w.window.compile("main.tex");
    assert_eq!(compiled["status"], "success", "{compiled}");

    let source = json!({ "mainRel": "main.tex", "texRel": "parts/one.tex", "line": 3 });
    let found = w.window.call("syncForward", source);
    assert_eq!(found, json!({ "page": 2 }));

    // The second of the page's lines, which are 12 points apart.
    let point = json!({ "mainRel": "main.tex", "page": 2, "x": 170, "y": 142 });
    let found = w.agent.call("syncInverse", point);
    assert_eq!(found, json!({ "rel": "parts/one.tex", "line": 3 }));
}
