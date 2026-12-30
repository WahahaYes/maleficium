//! Saving, renaming and deleting files, and who hears of it.

use std::fs;

use serde_json::{Value as Json, json};

use crate::{PAPER, World, holds};

#[test]
fn a_save_over_a_file_that_changed_on_disk_is_refused() {
    let w = World::new(&[("main.tex", "first")]);
    w.write("main.tex", "from another program");

    let save = json!({ "rel": "main.tex", "text": "mine", "base": "first" });
    let why = w.window.refused("fileSave", save);

    assert!(why.contains("changed on disk"), "{why}");
    assert_eq!(w.read("main.tex"), "from another program");
}

#[test]
fn a_file_that_cannot_be_written_keeps_its_text() {
    let w = World::new(&[("main.tex", "first")]);
    let path = w.project.join("main.tex");
    let writable = fs::metadata(&path).unwrap().permissions();
    let mut read_only = writable.clone();
    read_only.set_readonly(true);
    fs::set_permissions(&path, read_only).unwrap();

    let save = json!({ "rel": "main.tex", "text": "mine", "base": "first" });
    let why = w.window.refused("fileSave", save);

    assert!(why.contains("nothing was written: main.tex"), "{why}");
    assert_eq!(w.read("main.tex"), "first");
    // Windows removes no read-only file, and the test's folder has to go.
    fs::set_permissions(&path, writable).unwrap();
}

#[test]
fn an_agent_cannot_change_a_file_with_unsaved_text() {
    let w = World::new(&[("parts/one.tex", "saved"), ("deleted.tex", "old")]);
    let delete = json!({ "rel": "deleted.tex", "confirm": "deleted.tex" });
    let deleted = w.window.call("fileTrash", delete);
    for (rel, text) in [
        ("parts/one.tex", "saved and typed"),
        ("deleted.tex", "saved nowhere"),
    ] {
        let typed = json!({ "rel": rel, "text": text });
        w.window.call("bufferSync", typed);
    }
    let replace = json!({ "query": { "pattern": "saved" }, "replacement": "lost" });
    let previewed = w.agent.call("replacePreview", replace);
    let before = w.on_disk();

    let one = "parts/one.tex";
    for (op, params) in [
        (
            "fileSave",
            json!({ "rel": one, "text": "lost", "base": "saved" }),
        ),
        ("fileTrash", json!({ "rel": one, "confirm": one })),
        (
            "fileRename",
            json!({ "oldRel": "parts", "newRel": "chapters" }),
        ),
        ("fileUndoTrash", json!({ "token": deleted["token"] })),
        ("replaceApply", json!({ "token": previewed["token"] })),
    ] {
        let why = w.agent.refused(op, params);
        assert!(why.contains("unsaved in an editor"), "{op}: {why}");
        assert_eq!(w.on_disk(), before, "after {op}");
    }
}

#[test]
fn a_name_that_is_taken_is_never_overwritten() {
    let w = World::new(&[("a.tex", "a"), ("b.tex", "the first b")]);
    let delete = json!({ "rel": "b.tex", "confirm": "b.tex" });
    let deleted = w.window.call("fileTrash", delete);
    w.write("b.tex", "the second b");
    let before = w.on_disk();

    for (op, params) in [
        ("fileSave", json!({ "rel": "b.tex", "text": "new" })),
        (
            "fileRename",
            json!({ "oldRel": "a.tex", "newRel": "b.tex" }),
        ),
        ("fileUndoTrash", json!({ "token": deleted["token"] })),
    ] {
        let why = w.window.refused(op, params);
        assert!(why.contains("b.tex already exists"), "{op}: {why}");
        assert_eq!(w.on_disk(), before, "after {op}");
    }
}

#[cfg(unix)]
#[test]
fn a_save_keeps_the_link_and_the_permissions() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let w = World::new(&[("shared/paper.tex", "first")]);
    let file = w.project.join("shared/paper.tex");
    fs::set_permissions(&file, fs::Permissions::from_mode(0o750)).unwrap();
    symlink("shared/paper.tex", w.project.join("main.tex")).unwrap();

    let save = json!({ "rel": "main.tex", "text": "second", "base": "first" });
    w.window.call("fileSave", save);

    assert_eq!(
        w.on_disk()["project/main.tex"],
        "a link to shared/paper.tex"
    );
    assert_eq!(w.read("shared/paper.tex"), "second");
    let mode = fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(format!("{:o}", mode & 0o777), "750");
}

#[test]
fn a_project_gets_no_files_but_the_authors() {
    let main = r"\documentclass{article}\begin{document}
        \tableofcontents\include{parts/one}\end{document}";
    let w = World::new(&[("main.tex", main), ("parts/one.tex", r"\section{One}")]);
    let mut expected = w.on_disk();

    let edited = r"\section{One}\label{one}";
    let save = json!({ "rel": "parts/one.tex", "text": edited, "base": r"\section{One}" });
    w.window.call("fileSave", save);
    let compiled = w.window.compile("main.tex");
    assert_eq!(compiled["status"], "success", "{compiled}");
    let previewed = w.window.preview("main.tex");
    assert_eq!(previewed["status"], "success", "{previewed}");

    expected.insert("project/parts/one.tex".to_owned(), edited.to_owned());
    assert_eq!(w.on_disk(), expected);
}

#[test]
fn the_main_file_follows_its_rename() {
    for new in ["thesis.tex", "Paper.tex"] {
        let w = World::new(&[("another.tex", PAPER), ("paper.tex", PAPER)]);
        w.window.call("mainSet", json!({ "rel": "paper.tex" }));

        let rename = json!({ "oldRel": "paper.tex", "newRel": new });
        w.window.call("fileRename", rename);

        let main = json!({ "rel": new, "source": "config" });
        w.window.hears("mainChanged", json!({ "main": main }));
        let names: Vec<_> = w.on_disk().into_keys().collect();
        let renamed = format!("project/{new}");
        assert!(names.contains(&renamed), "{renamed} is not in {names:?}");
    }
}

#[test]
fn the_window_hears_what_another_program_changes() {
    let w = World::new(&[("main.tex", PAPER), ("main.aux", "")]);
    let listed = || {
        let files = w.window.call("fileList", json!({ "rel": "" }));
        let names = files.as_array().unwrap().iter().map(|f| f["name"].clone());
        names.collect::<Vec<_>>()
    };
    let hears = |rel: &str, deleted: bool| {
        let change = json!({ "rel": rel, "deleted": deleted });
        w.window
            .hears("filesChanged", json!({ "changes": [change] }));
        let kind = json!({ "op": { "type": "changedOnDisk" }, "rels": [rel] });
        w.window
            .hears("log", json!({ "actor": "app", "kind": kind }));
    };

    w.write("notes.tex", "with text");
    hears("notes.tex", false);
    assert_eq!(listed(), ["main.tex", "notes.tex"]);

    fs::rename(w.project.join("notes.tex"), w.project.join("ideas.tex")).unwrap();
    hears("ideas.tex", false);
    assert_eq!(listed(), ["ideas.tex", "main.tex"]);

    fs::remove_file(w.project.join("ideas.tex")).unwrap();
    hears("ideas.tex", true);
    assert_eq!(listed(), ["main.tex"]);
}

/// The project's folder is moved away, and later another is put in its place.
#[cfg(target_os = "linux")]
#[test]
fn a_project_folder_that_comes_back_is_followed() {
    let w = World::new(&[("main.tex", PAPER)]);
    let hears_of_change = || w.window.hears("filesChanged", json!({}));
    let old = w.folder.path().join("old");
    fs::rename(&w.project, &old).unwrap();
    fs::write(old.join("notes.tex"), "").unwrap();
    hears_of_change();

    w.write("new.tex", "");
    w.window.call("fileList", json!({ "rel": "" }));
    hears_of_change();

    w.write("later.tex", "");
    let change = json!({ "rel": "later.tex", "deleted": false });
    w.window
        .hears("filesChanged", json!({ "changes": [change] }));
}

#[test]
fn the_window_hears_what_an_agent_does() {
    let w = World::new(&[("main.tex", PAPER)]);

    w.agent
        .call("fileSave", json!({ "rel": "notes.tex", "text": "" }));
    let change = json!({ "rel": "notes.tex" });
    w.window
        .hears("filesChanged", json!({ "changes": [change] }));

    let compiled = w.agent.compile("main.tex");
    assert_eq!(compiled["status"], "success", "{compiled}");
    w.window
        .hears("outputChanged", json!({ "main": "main.tex" }));
    let kind = json!({ "type": "compile", "what": { "type": "finished" } });
    w.window
        .hears("log", json!({ "actor": "agent", "kind": kind }));

    let log = w.window.call("logTail", json!({}));
    let of_notes = |entry: &&Json| holds(&entry["kind"], &json!({ "rels": ["notes.tex"] }));
    let entries = log.as_array().unwrap().iter().filter(of_notes);
    let actors: Vec<_> = entries.map(|entry| &entry["actor"]).collect();
    assert_eq!(actors, ["agent"]);
}

#[test]
fn an_agent_stays_in_the_project() {
    let w = World::new(&[("main.tex", PAPER), ("../outside/secret.tex", PAPER)]);
    let secret = w.folder.path().join("outside/secret.tex");
    let paths = vec!["../outside/secret.tex", secret.to_str().unwrap()];
    #[cfg(unix)]
    let paths = {
        use std::os::unix::fs::symlink;
        symlink("../outside", w.project.join("folder")).unwrap();
        symlink("../outside/secret.tex", w.project.join("file.tex")).unwrap();
        [paths, vec!["folder/secret.tex", "file.tex"]].concat()
    };
    let before = w.on_disk();

    for path in paths {
        let mut calls = vec![
            ("fileRead", json!({ "rel": path })),
            (
                "fileSave",
                json!({ "rel": path, "text": "", "base": PAPER }),
            ),
            ("compileStart", json!({ "mainRel": path })),
        ];
        // A link itself is in the project, and may be renamed or deleted.
        if path != "file.tex" {
            calls.extend([
                (
                    "fileRename",
                    json!({ "oldRel": path, "newRel": "mine.tex" }),
                ),
                (
                    "fileRename",
                    json!({ "oldRel": "main.tex", "newRel": path }),
                ),
                ("fileTrash", json!({ "rel": path, "confirm": path })),
            ]);
        }
        for (op, params) in calls {
            w.agent.refused(op, params);
            assert_eq!(w.on_disk(), before, "after {op} of {path}");
        }
    }
}

/// A deleted file goes back to its own place, and nothing else comes along.
#[cfg(unix)]
#[test]
fn an_undone_delete_stays_in_the_project() {
    use std::os::unix::fs::symlink;
    let w = World::new(&[("parts/one.tex", "one"), ("../outside/secret.tex", PAPER)]);
    symlink("../outside", w.project.join("link")).unwrap();
    let delete = |rel: &str| {
        let deleted = w
            .agent
            .call("fileTrash", json!({ "rel": rel, "confirm": rel }));
        deleted["token"].as_str().unwrap().to_owned()
    };
    let (one, link) = (delete("parts/one.tex"), delete("link"));
    fs::remove_dir(w.project.join("parts")).unwrap();
    symlink("../outside", w.project.join("parts")).unwrap();
    let before = w.on_disk();

    let through_link = format!("{link}/secret.tex");
    let outside = w.folder.path().join("outside/secret.tex");
    for token in [
        &*one,
        &*through_link,
        "1/../../outside/secret.tex",
        outside.to_str().unwrap(),
    ] {
        w.agent.refused("fileUndoTrash", json!({ "token": token }));
        assert_eq!(w.on_disk(), before, "after {token}");
    }
}

#[test]
fn a_delete_needs_a_file_and_its_confirmation() {
    let w = World::new(&[("main.tex", PAPER), ("parts/one.tex", "")]);
    let before = w.on_disk();

    for (delete, reason) in [
        (json!({ "rel": "main.tex" }), "confirm set to main.tex"),
        (
            json!({ "rel": "main.tex", "confirm": "one.tex" }),
            "confirm set to main.tex",
        ),
        (
            json!({ "rel": "parts", "confirm": "parts" }),
            "not a file: parts",
        ),
    ] {
        let why = w.agent.refused("fileTrash", delete);
        assert!(why.contains(reason), "{why}");
        assert_eq!(w.on_disk(), before);
    }
}
