//! Undoing a delete, the revisions of a file, and a replace across files.

use std::fs;

use serde_json::{Value as Json, json};

use crate::{Client, World};

#[test]
fn a_delete_is_undone_after_a_restart() {
    let mut w = World::new(&[("parts/one.tex", "the text")]);
    let delete = json!({ "rel": "parts/one.tex", "confirm": "parts/one.tex" });
    w.window.call("fileTrash", delete);
    assert!(!w.project.join("parts/one.tex").exists());

    w.restart();
    let deleted = w.window.call("trashList", json!({}));
    assert_eq!(deleted[0]["rel"], "parts/one.tex", "{deleted}");
    let undo = json!({ "token": deleted[0]["token"] });
    w.window.call("fileUndoTrash", undo);

    assert_eq!(w.read("parts/one.tex"), "the text");
}

#[cfg(unix)]
#[test]
fn deleting_a_link_keeps_what_it_leads_to() {
    let w = World::new(&[("main.tex", "")]);
    crate::write(&w.folder.path().join("outside.tex"), "the original");
    std::os::unix::fs::symlink("../outside.tex", w.project.join("link.tex")).unwrap();
    let mut expected = w.on_disk();

    let delete = json!({ "rel": "link.tex", "confirm": "link.tex" });
    w.window.call("fileTrash", delete);

    expected.remove("project/link.tex");
    assert_eq!(w.on_disk(), expected);
}

/// It is not offered for an undo either.
#[cfg(unix)]
#[test]
fn a_delete_that_fails_leaves_the_file_alone() {
    use std::os::unix::fs::PermissionsExt;
    let w = World::new(&[("parts/one.tex", "one"), ("parts/two.tex", "two")]);
    let parts = w.project.join("parts");
    let set = |path, mode| fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    set(parts.join("two.tex"), 0o000);
    set(parts.clone(), 0o555);

    for rel in ["parts/one.tex", "parts/two.tex"] {
        let why = w
            .window
            .refused("fileTrash", json!({ "rel": rel, "confirm": rel }));
        assert!(why.contains("delete failed"), "{why}");
    }

    set(parts.clone(), 0o755);
    set(parts.join("two.tex"), 0o644);
    assert_eq!(w.read("parts/one.tex"), "one");
    assert_eq!(w.read("parts/two.tex"), "two");
    fs::remove_dir_all(parts).unwrap();
    assert_eq!(w.window.call("trashList", json!({})), json!([]));
}

#[test]
fn every_text_that_was_saved_or_replaced_is_kept() {
    let w = World::new(&[("parts/saved.tex", "one"), ("parts/replaced.tex", "old")]);

    let save = json!({ "rel": "parts/saved.tex", "text": "two", "base": "one" });
    w.window.call("fileSave", save);
    let save = json!({ "rel": "parts/saved.tex", "text": "three", "base": "two" });
    w.agent.call("fileSave", save);
    let previewed = preview_old_to_new(&w.agent);
    w.agent.call("replaceApply", previewed);
    // They follow the file, by its own rename and by that of its folder.
    for (old, new) in [
        ("parts/saved.tex", "parts/renamed.tex"),
        ("parts", "chapters"),
    ] {
        w.window
            .call("fileRename", json!({ "oldRel": old, "newRel": new }));
    }

    let kept = |rel| -> Vec<Json> {
        let history = w.window.call("historyList", json!({ "rel": rel }));
        let revisions = history["revisions"].as_array().unwrap();
        let text = |kept: &Json| {
            let revision = json!({ "rel": rel, "rev": kept["rev"] });
            w.window.call("historyRestore", revision)
        };
        revisions.iter().map(text).collect()
    };
    assert_eq!(kept("chapters/renamed.tex"), ["three", "two", "one"]);
    assert_eq!(kept("chapters/replaced.tex"), ["new", "old"]);
}

#[test]
fn a_replace_changes_every_file_or_none_and_is_undone_at_once() {
    let w = World::new(&[("a.tex", "old old"), ("b.tex", "one old"), ("c.tex", "Old")]);

    let previewed = preview_old_to_new(&w.window);
    w.write("b.tex", "another old");
    let before = w.on_disk();
    let why = w.window.refused("replaceApply", previewed);
    assert!(why.contains("nothing replaced: b.tex"), "{why}");
    assert_eq!(w.on_disk(), before);

    let changed = json!({ "changes": [{ "rel": "b.tex" }] });
    w.window.hears("filesChanged", changed);
    let previewed = preview_old_to_new(&w.window);
    let applied = w.window.call("replaceApply", previewed);
    assert_eq!(w.read("a.tex"), "new new");
    assert_eq!(w.read("b.tex"), "another new");
    assert_eq!(w.read("c.tex"), "Old");

    let rename = json!({ "oldRel": "a.tex", "newRel": "d.tex" });
    w.window.call("fileRename", rename);
    let undo = json!({ "batch": applied["batch"] });
    w.window.call("replaceUndo", undo);
    let mut expected = before;
    let a = expected.remove("project/a.tex").unwrap();
    expected.insert("project/d.tex".to_owned(), a);
    assert_eq!(w.on_disk(), expected);
}

/// Previews the replacement of every `old` by `new`, and returns what applies it.
#[track_caller]
fn preview_old_to_new(client: &Client) -> Json {
    let query = json!({ "pattern": "old", "caseSensitive": true });
    let replace = json!({ "query": query, "replacement": "new" });
    let previewed = client.call("replacePreview", replace);
    json!({ "token": previewed["token"] })
}
