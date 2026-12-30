//! Compiling: which file and which text, what a client is told, and what a run
//! leaves behind.

use std::fs;

use serde_json::{Value as Json, json};

use crate::{World, problems};

const PAPER: &str = r"\documentclass{article}\begin{document}Hello\end{document}";
/// Compiles until it is cancelled.
const ENDLESS: &str = r"\documentclass{article}\begin{document}\def\x{\x}\x\end{document}";
/// Has the word on its third line on the first page, and [`MOVED`] on the second.
const FIRST: &str = "\\documentclass{article}\\begin{document}\nOne.\nWord.\\end{document}";
const MOVED: &str =
    "\\documentclass{article}\\begin{document}\nOne.\\newpage\nWord.\\end{document}";

#[test]
fn an_agent_compiles_the_saved_text_and_hears_of_unsaved_text() {
    let w = World::new(&[("main.tex", FIRST)]);
    let main = json!({ "mainRel": "main.tex" });

    let typed = json!({ "rel": "main.tex", "text": MOVED });
    w.window.call("bufferSync", typed);
    let started = w.agent.call("compileStart", main.clone());
    assert_eq!(started["unsaved"], json!(["main.tex"]));
    w.agent.succeeded(&started);
    assert_eq!(w.agent.page("main.tex", 3), 1);

    let save = json!({ "rel": "main.tex", "text": MOVED, "base": FIRST });
    w.window.call("fileSave", save);
    let started = w.agent.call("compileStart", main);
    assert_eq!(started["unsaved"], json!([]));
    w.agent.succeeded(&started);
    assert_eq!(w.agent.page("main.tex", 3), 2);
}

#[test]
fn the_window_and_an_agent_have_the_same_main_file() {
    let mut w = World::new(&[
        ("chosen.tex", ""),
        ("named.tex", ""),
        ("notes.tex", "% !TeX root = named.tex\n"),
        ("paper.tex", PAPER),
    ]);
    let is_main = |w: &World, main: &str| {
        for client in [&w.window, &w.agent] {
            let session = client.call("sessionInfo", json!({}));
            let found = &session["projects"][0]["main"];
            assert_eq!(found["rel"], main, "{found}");
        }
    };

    is_main(&w, "paper.tex");
    w.window.call("viewReport", json!({ "rel": "notes.tex" }));
    is_main(&w, "named.tex");
    w.window.call("mainSet", json!({ "rel": "chosen.tex" }));
    w.window.compile("paper.tex");
    is_main(&w, "chosen.tex");
    w.restart();
    is_main(&w, "chosen.tex");
}

#[test]
fn a_compile_that_fails_or_is_cancelled_keeps_the_last_pdf() {
    let w = World::new(&[("main.tex", PAPER)]);
    w.window.compile("main.tex");
    let pdf = w.window.pdf("main.tex");

    w.write("main.tex", r"\documentclass{article}\begin{document}\wrong");
    let failed = w.window.compile("main.tex");
    assert_eq!(failed["status"], "failed", "{failed}");
    assert!(w.window.pdf("main.tex") == pdf, "the PDF changed");

    w.write("main.tex", ENDLESS);
    let started = running(&w);
    w.window.call("jobCancel", json!({ "job": started["job"] }));
    let cancelled = w.window.outcome(&started);
    assert_eq!(cancelled["status"], "cancelled", "{cancelled}");
    assert!(w.window.pdf("main.tex") == pdf, "the PDF changed");
}

/// Starts to compile `main.tex` and waits until the engine runs.
#[track_caller]
fn running(w: &World) -> Json {
    let started = w
        .window
        .call("compileStart", json!({ "mainRel": "main.tex" }));
    let runs = json!({ "job": { "id": started["job"], "progress": { "phase": "tex" } } });
    w.window.hears("job", runs);
    started
}

#[test]
fn a_compile_asked_for_after_a_save_shows_the_saved_text() {
    let w = World::new(&[("main.tex", ENDLESS)]);
    let first = running(&w);

    w.write("main.tex", MOVED);
    let second = w.agent.call("compileStart", json!({}));
    w.agent.call("jobCancel", json!({ "job": first["job"] }));

    w.agent.succeeded(&second);
    assert_eq!(w.agent.page("main.tex", 3), 2);
}

#[test]
fn a_cancelled_compile_makes_way_for_the_next() {
    let w = World::new(&[("main.tex", ENDLESS)]);
    let started = running(&w);

    w.agent.call("jobCancel", json!({ "job": started["job"] }));
    let cancelled = w.window.outcome(&started);
    assert_eq!(cancelled["status"], "cancelled", "{cancelled}");

    w.write("main.tex", PAPER);
    assert_eq!(w.window.compile("main.tex")["status"], "success");
}

#[test]
fn an_agent_can_ask_again_for_a_job_that_outlasts_a_call() {
    let w = World::new(&[("main.tex", ENDLESS)]);
    let started = running(&w);

    let ask = json!({ "job": started["job"], "waitMs": 10 });
    for _ in 0..2 {
        let polled = w.agent.call("jobPoll", ask.clone());
        assert_eq!(polled["state"]["type"], "running", "{polled}");
    }
    w.window.call("jobCancel", json!({ "job": started["job"] }));
    for _ in 0..2 {
        assert_eq!(w.agent.outcome(&started)["status"], "cancelled");
    }
}

#[test]
fn each_problem_is_listed_once_with_its_file_and_line() {
    let main = "\\documentclass{article}\\begin{document}\n\\label{twice}\n\
        \\input{parts/one}\n\\input{parts/two}\n\\end{document}";
    let one = "\\ref{none}\n\n\\cite{nobody}\n\n\\label{twice}\n";
    let compile = |two| {
        let files = [
            ("main.tex", main),
            ("parts/one.tex", one),
            ("parts/two.tex", two),
        ];
        problems(&World::new(&files).window.compile("main.tex"))
    };

    let used = [
        "warning parts/one.tex:1 Reference `none' on page 1 undefined on input line 1",
        "warning parts/one.tex:3 Citation `nobody' on page 1 undefined on input line 3",
    ];
    let mut wanted = vec!["error parts/two.tex:3 Undefined control sequence"];
    wanted.extend(used);
    assert_eq!(compile("Fine.\n\n\\wrong\n"), wanted);

    let mut wanted = vec![
        "warning main.tex:2 Label `twice' multiply defined",
        "warning parts/one.tex:5 Label `twice' multiply defined",
    ];
    wanted.extend(used);
    assert_eq!(compile("Fine."), wanted);
}

#[test]
fn past_a_hundred_problems_the_errors_are_listed_and_the_rest_counted() {
    let too_wide = "\\hbox to 1pt{wide}\n\n".repeat(120);
    let main = format!("\\documentclass{{article}}\\begin{{document}}\n{too_wide}\\wrong");
    let w = World::new(&[("main.tex", &main)]);

    let compiled = w.window.compile("main.tex");

    let listed = problems(&compiled);
    assert_eq!(listed.len(), 100);
    assert_eq!(listed[0], "error main.tex:242 Undefined control sequence");
    assert_eq!(compiled["truncated"], 21);
}

#[test]
fn what_a_paper_lacks_is_named() {
    let compile = |asks: &str| {
        let main = format!(
            "\\documentclass{{article}}\n{asks}\n\\begin{{document}}Hello\\end{{document}}"
        );
        World::new(&[("main.tex", &main)])
            .window
            .compile("main.tex")
    };

    for (asks, lacks) in [
        (r"\usepackage{nosuch}", "nosuch.sty"),
        (
            r"\usepackage{fontspec}\setmainfont{No Such Font}",
            "No Such Font",
        ),
        (r"\usepackage{minted}", "minted"),
    ] {
        let failed = compile(asks);
        assert_eq!(failed["status"], "failed", "{failed}");
        assert_eq!(failed["missing"]["file"], lacks, "{failed}");
        let why = failed["message"].as_str().unwrap();
        assert!(why.contains(lacks), "{why}");
    }

    let compiled = compile(r"\IfFileExists{nosuch.sty}{\usepackage{nosuch}}{}");
    assert_eq!(compiled["status"], "success", "{compiled}");
    let wanted = "warning main.tex:2 neither the project nor the TeX files have nosuch.sty";
    assert_eq!(problems(&compiled), [wanted]);
}

#[test]
fn clean_removes_the_output_and_no_source() {
    let main = r"\documentclass{article}\begin{document}\include{parts/one}\end{document}";
    let w = World::new(&[("main.tex", main), ("parts/one.tex", "One.")]);
    let sources = w.on_disk();
    let of_main = json!({ "mainRel": "main.tex" });
    w.window.compile("main.tex");

    w.window.call("outputsClean", of_main.clone());
    let left = w.window.call("outputInfo", of_main.clone());
    assert_eq!(left["stamp"], Json::Null, "{left}");
    assert_eq!(w.on_disk(), sources);
    assert_eq!(w.window.compile("main.tex")["status"], "success");

    w.write("main.tex", ENDLESS);
    running(&w);
    let why = w.window.refused("outputsClean", of_main);
    assert!(why.contains("a compile"), "{why}");
}

#[test]
fn only_the_apps_own_tex_files_are_removed() {
    let mut w = World::new(&[("main.tex", "")]);
    for file in ["0123456789abcdef/article.cls", "notes/mine.txt"] {
        crate::write(&w.folder.path().join("tex").join(file), "text");
    }
    // Never the TeX files of this machine: a service that is wrong deletes them.
    w.engine.tex = w.folder.path().join("tex/0123456789abcdef");
    w.engine.tex_pinned = false;
    w.restart();
    let why = w.window.refused("texRemove", json!({}));
    assert!(why.contains("a TeX folder of your own"), "{why}");

    w.engine.tex_pinned = true;
    w.restart();
    let mut expected = w.on_disk();

    let removable = w.window.call("texRemovable", json!({}));
    assert_eq!(removable["bytes"], 4096, "{removable}");
    w.window.call("texRemove", json!({}));

    expected.retain(|path, _| !path.starts_with("tex/0123456789abcdef"));
    let mut left = w.on_disk();
    left.remove("tex/0123456789abcdef.lock");
    assert_eq!(left, expected);
}

#[test]
fn no_compile_runs_once_the_engine_was_replaced() {
    let mut w = World::new(&[("main.tex", PAPER)]);
    let installed = w.engine.exe.take().unwrap();
    let engine = w.folder.path().join(installed.file_name().unwrap());
    fs::copy(installed, &engine).unwrap();
    w.engine.exe = Some(engine.clone());
    w.restart();
    assert_eq!(w.window.compile("main.tex")["status"], "success");

    fs::write(&engine, "of another version").unwrap();
    let why = w.window.refused("compileStart", json!({}));
    assert!(why.contains("Maleficium was updated"), "{why}");
    let save = json!({ "rel": "main.tex", "text": "", "base": PAPER });
    w.window.call("fileSave", save);
}
