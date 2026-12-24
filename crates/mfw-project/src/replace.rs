//! Replace across a project: preview a plan, apply it by token, undo it as
//! one history batch. Apply refuses the whole plan when any file it covers has
//! changed since the preview, takes no writes or would grow past what history
//! keeps. Before anything is written, every file's prior content goes into one
//! history batch, so one undo restores them all. When a write fails, the files
//! already written get their old text back.

use typed_path::{Utf8UnixPath, Utf8UnixPathBuf};

use std::io::Read;
use std::sync::Mutex;

use crate::history::ReplaceUndone;
use crate::live::Indexes;
use crate::watch::OwnWrites;
use crate::{Project, RootId, fs, history, live};
use mfw_structure::replace::{self, BufferEdit, Planned, ReplaceApplied, ReplacePreview};
use mfw_structure::search::Query;

/// Plans held for apply; the oldest is dropped past this.
const MAX_PLANS: usize = 8;

struct Held {
    root_id: RootId,
    files: Vec<Planned>,
    replacements: u32,
}

/// Plans held for apply, keyed by token, oldest first.
#[derive(Default)]
pub struct Plans(Mutex<Vec<(String, Held)>>);

/// Plan replacing every match of `q` with `replacement`.
pub fn preview(
    p: &Project,
    indexes: &Indexes,
    plans: &Plans,
    q: &Query,
    replacement: &str,
    main_rel: Option<&Utf8UnixPath>,
) -> Result<ReplacePreview, String> {
    let (files, hunks_truncated) = live::with(p, indexes, |l| {
        replace::plan(&l.index, q, replacement, main_rel.map(Utf8UnixPath::as_str))
    })??;
    let replacements = files.iter().map(|f| f.file.replacements).sum();
    let seed = format!(
        "{}\0{}\0{:?}\0{}",
        p.id,
        replacement,
        q,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    let token = format!(
        "r{}",
        mfw_structure::revision(
            std::iter::once(("plan", seed.as_str())).chain(
                files
                    .iter()
                    .map(|f| (f.file.rel.as_str(), f.file.revision.as_str()))
            )
        )
    );
    let out = ReplacePreview {
        token: token.clone(),
        files: files.iter().map(|f| f.file.clone()).collect(),
        replacements,
        hunks_truncated,
    };
    let mut held = plans
        .0
        .lock()
        .map_err(|_| "plan store poisoned".to_string())?;
    held.push((
        token,
        Held {
            root_id: p.id,
            files,
            replacements,
        },
    ));
    while held.len() > MAX_PLANS {
        held.remove(0);
    }
    Ok(out)
}

/// Apply a previewed plan. Files named in `keep_open` are not written: their
/// new text comes back in `edits` for the caller's open buffers. Every file,
/// written or not, is in the returned history batch.
pub fn apply(
    p: &Project,
    indexes: &Indexes,
    own: &OwnWrites,
    plans: &Plans,
    token: &str,
    keep_open: &[Utf8UnixPathBuf],
) -> Result<ReplaceApplied, String> {
    let held = {
        let mut plans = plans
            .0
            .lock()
            .map_err(|_| "plan store poisoned".to_string())?;
        let i = plans
            .iter()
            .position(|(t, h)| t == token && h.root_id == p.id)
            .ok_or_else(|| "unknown or expired replace plan: preview again".to_string())?;
        plans.remove(i).1
    };
    let stale: Vec<String> = live::with(p, indexes, |l| {
        held.files
            .iter()
            .filter(|f| {
                l.index.get(f.file.rel.as_str()).map(|v| v.revision)
                    != Some(f.file.revision.as_str())
            })
            .map(|f| f.file.rel.to_string())
            .collect()
    })?;
    unchanged(&stale)?;
    // The undo keeps the text it replaces, so history must take the new text too.
    for f in &held.files {
        history::check_keepable(f.file.rel.as_str(), f.after.len())
            .map_err(|e| format!("nothing replaced, the new text of {e}"))?;
    }
    // The index can lag behind the disk, and holds an unsaved buffer's text.
    let mut targets = Vec::new();
    let mut stale = Vec::new();
    for f in held
        .files
        .iter()
        .filter(|f| !keep_open.contains(&f.file.rel))
    {
        let abs = fs::resolve_in(p, f.file.rel.as_str())?;
        let mut disk = Vec::new();
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&abs)
            .and_then(|mut file| file.read_to_end(&mut disk))
            .map_err(|e| format!("nothing replaced, cannot write {}: {e}", f.file.rel))?;
        if disk != f.before.as_bytes() {
            stale.push(f.file.rel.to_string());
        }
        targets.push(f);
    }
    unchanged(&stale)?;
    let prior: Vec<(String, Vec<u8>)> = held
        .files
        .iter()
        .map(|f| (f.file.rel.to_string(), f.before.clone().into_bytes()))
        .collect();
    let batch = history::record_batch(p, &prior)?;
    let edits = held
        .files
        .iter()
        .filter(|f| keep_open.contains(&f.file.rel))
        .map(|f| BufferEdit {
            rel: f.file.rel.clone(),
            text: f.after.clone(),
        })
        .collect();
    let mut written = Vec::new();
    for (i, f) in targets.iter().enumerate() {
        let (rel, before) = (f.file.rel.as_str(), f.before.as_bytes());
        let done = fs::write_over(p, own, rel, Some(before), f.after.as_bytes(), true);
        if let Err(e) = done {
            let state = put_back(p, own, &targets[..i]);
            let rels: Vec<_> = targets[..=i].iter().map(|f| &f.file.rel).collect();
            if let Err(e) = live::touch(p, indexes, &rels) {
                eprintln!("index for {} missed {} changes: {e}", p.id, rels.len());
            }
            return Err(format!("{e}{state}"));
        }
        written.push(f.file.rel.clone());
    }
    live::touch(p, indexes, &written)?;
    Ok(ReplaceApplied {
        batch,
        written,
        edits,
        replacements: held.replacements,
    })
}

/// Gives the files a replace wrote their old text back, but for one that has
/// changed since. Returns what came of it, in words.
fn put_back(p: &Project, own: &OwnWrites, written: &[&Planned]) -> String {
    let stuck: Vec<&str> = written
        .iter()
        .filter(|f| {
            let (before, after) = (f.before.as_bytes(), f.after.as_bytes());
            fs::write_over(p, own, f.file.rel.as_str(), Some(after), before, true).is_err()
        })
        .map(|f| f.file.rel.as_str())
        .collect();
    if written.is_empty() {
        String::new()
    } else if stuck.is_empty() {
        "; the files before it are put back".to_string()
    } else {
        format!(
            "; the files before it are put back, but for {}, whose old text is in history",
            stuck.join(", ")
        )
    }
}

/// Refuses a plan whose files in `stale` do not hold the text it was made from.
fn unchanged(stale: &[String]) -> Result<(), String> {
    if stale.is_empty() {
        return Ok(());
    }
    Err(format!(
        "changed since the preview or unsaved in an editor, nothing replaced: {}",
        stale.join(", ")
    ))
}

/// Undo a replace: every file of the batch as it was before, on disk or, for
/// the files in `keep_open`, as `edits` for the caller's open buffers.
pub fn undo(
    p: &Project,
    indexes: &Indexes,
    own: &OwnWrites,
    batch: &str,
    keep_open: &[Utf8UnixPathBuf],
) -> Result<ReplaceUndone, String> {
    let done = history::restore_batch(p, own, batch, keep_open)?;
    let rels: Vec<_> = done.restored.iter().map(|f| f.rel.clone()).collect();
    live::touch(p, indexes, &rels)?;
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_scratch;
    use std::path::PathBuf;

    /// A project and the session's state of it.
    struct Session {
        p: Project<'static>,
        dir: PathBuf,
        indexes: Indexes,
        own: OwnWrites,
        plans: Plans,
    }

    fn session(name: &'static str, files: &[(&str, &str)]) -> Session {
        let (p, dir) = test_scratch::project(name, files);
        Session {
            p,
            dir,
            indexes: Indexes::default(),
            own: OwnWrites::default(),
            plans: Plans::default(),
        }
    }

    impl Session {
        fn preview(&self, q: &Query, replacement: &str) -> ReplacePreview {
            preview(&self.p, &self.indexes, &self.plans, q, replacement, None).unwrap()
        }

        fn apply(&self, token: &str, open: &[Utf8UnixPathBuf]) -> Result<ReplaceApplied, String> {
            apply(&self.p, &self.indexes, &self.own, &self.plans, token, open)
        }

        fn undo(&self, batch: &str, open: &[Utf8UnixPathBuf]) -> Result<ReplaceUndone, String> {
            undo(&self.p, &self.indexes, &self.own, batch, open)
        }

        fn read(&self, rel: &str) -> String {
            std::fs::read_to_string(self.dir.join(rel)).unwrap()
        }
    }

    fn q(p: &str) -> Query {
        Query {
            pattern: p.into(),
            ..Default::default()
        }
    }

    #[test]
    fn preview_apply_undo_round_trips_bytes() {
        let s = &session(
            "rp-roundtrip",
            &[
                ("a.tex", "old old\r\n"),
                ("ch/b.tex", "old\n"),
                ("c.tex", "keep"),
            ],
        );
        let p = s.preview(&q("old"), "new");
        assert_eq!((p.files.len(), p.replacements), (2, 3));
        assert_eq!(s.read("a.tex"), "old old\r\n", "preview writes nothing");
        let a = s.apply(&p.token, &[]).unwrap();
        assert_eq!(a.written, ["a.tex", "ch/b.tex"]);
        assert_eq!(s.read("a.tex"), "new new\r\n");
        assert_eq!(s.read("ch/b.tex"), "new\n");
        assert!(s.apply(&p.token, &[]).is_err(), "a plan applies once");
        // The index sees the write at once.
        let again = s.preview(&q("old"), "new");
        assert!(again.files.is_empty());
        let undone = s.undo(&a.batch, &[]).unwrap();
        assert_eq!((undone.restored.len(), undone.edits.len()), (2, 0));
        assert_eq!(s.read("a.tex"), "old old\r\n");
        assert_eq!(s.read("ch/b.tex"), "old\n");
        assert_eq!(s.read("c.tex"), "keep");

        // A file that has grown past what history keeps is not overwritten,
        // and the undo says which one and why.
        let big = "x".repeat(history::SNAPSHOT_MAX_FILE_BYTES as usize + 1);
        std::fs::write(s.dir.join("ch/b.tex"), &big).unwrap();
        let undone = s.undo(&a.batch, &[]).unwrap();
        assert_eq!(undone.restored.len(), 1);
        assert_eq!(undone.skipped.len(), 1);
        assert_eq!(undone.skipped[0].rel, "ch/b.tex");
        assert!(undone.skipped[0].reason.contains("over 2 MB"));
        assert_eq!(s.read("ch/b.tex"), big);

        // A folder that became a link out of the project takes neither an
        // undo nor a restored revision; the batch's other files come back.
        #[cfg(unix)]
        {
            let outside = test_scratch::dir("rp-roundtrip-outside");
            let _ = std::fs::remove_dir_all(&outside);
            std::fs::create_dir_all(&outside).unwrap();
            std::fs::write(outside.join("b.tex"), "outside").unwrap();
            std::fs::remove_dir_all(s.dir.join("ch")).unwrap();
            std::os::unix::fs::symlink(&outside, s.dir.join("ch")).unwrap();
            std::fs::write(s.dir.join("a.tex"), "edited").unwrap();
            let undone = s.undo(&a.batch, &[]).unwrap();
            assert_eq!(undone.restored.len(), 1);
            assert_eq!(undone.skipped.len(), 1);
            assert_eq!(undone.skipped[0].rel, "ch/b.tex");
            assert!(undone.skipped[0].reason.contains("outside project"));
            assert_eq!(s.read("a.tex"), "old old\r\n");
            let b = Utf8UnixPath::new("ch/b.tex");
            let rev = &history::list(&s.p, b)[0].rev;
            assert!(history::get(&s.p, b, rev).is_ok());
            assert!(history::restore(&s.p, &s.own, b, rev).is_err());
            assert_eq!(
                std::fs::read_to_string(outside.join("b.tex")).unwrap(),
                "outside"
            );
        }
    }

    #[test]
    fn a_stale_plan_is_refused_whole() {
        let s = &session("rp-stale", &[("a.tex", "x"), ("b.tex", "x")]);
        let p = s.preview(&q("x"), "y");
        std::fs::write(s.dir.join("b.tex"), "x changed").unwrap();
        let e = s.apply(&p.token, &[]).unwrap_err();
        assert!(e.contains("b.tex"), "{e}");
        assert_eq!(s.read("a.tex"), "x", "nothing replaced");

        // So is one that would grow a file past what history keeps: its undo
        // could not keep the new text.
        let half = "y".repeat(history::SNAPSHOT_MAX_FILE_BYTES as usize / 2);
        let grows = format!("{half}\nx");
        std::fs::write(s.dir.join("b.tex"), &grows).unwrap();
        let p = s.preview(&q("x"), &half);
        let e = s.apply(&p.token, &[]).unwrap_err();
        assert!(e.contains("b.tex") && e.contains("over 2 MB"), "{e}");
        assert_eq!(s.read("a.tex"), "x");
        assert_eq!(s.read("b.tex"), grows);
        assert!(s.apply("r-unknown", &[]).is_err());

        // The disk decides, not the index: an outside edit the watcher has
        // not reported yet is kept, and so is a saved text under an unsaved
        // buffer the caller did not say it holds.
        std::fs::write(s.dir.join("b.tex"), "x").unwrap();
        live::open(&s.p, &s.indexes).unwrap();
        live::set_watched(&s.indexes, s.p.id, true).unwrap();
        let refused = |change: &dyn Fn(), kept: &str| {
            let p = s.preview(&q("x"), "y");
            assert_eq!(p.files.len(), 2);
            change();
            let e = s.apply(&p.token, &[]).unwrap_err();
            assert!(e.contains("b.tex") && !e.contains("a.tex"), "{e}");
            assert_eq!(s.read("a.tex"), "x");
            assert_eq!(s.read("b.tex"), kept);
        };
        let edit = || std::fs::write(s.dir.join("b.tex"), "x outside").unwrap();
        refused(&edit, "x outside");
        live::touch(&s.p, &s.indexes, &["b.tex"]).unwrap();
        let b = Utf8UnixPath::new("b.tex");
        live::overlay(&s.indexes, s.p.id, b, Some("x unsaved".into())).unwrap();
        refused(&|| (), "x outside");
        live::overlay(&s.indexes, s.p.id, b, None).unwrap();
        // So is what comes while the plan's texts go into history, which waits
        // here for its lock: an edit, or a link that leads out of the project.
        #[cfg(unix)]
        let outside = test_scratch::dir("rp-stale-outside.tex");
        let history = s.p.dirs.data().join("maleficium-history");
        let lock = history.join(s.p.id.to_string());
        std::fs::create_dir_all(&lock).unwrap();
        let lock = std::fs::File::create(lock.join("lock")).unwrap();
        let meanwhile = |change: &dyn Fn(), kept: &str| {
            let p = s.preview(&q("x"), "y");
            lock.lock().unwrap();
            let e = std::thread::scope(|scope| {
                let done = scope.spawn(|| s.apply(&p.token, &[]).unwrap_err());
                std::thread::sleep(std::time::Duration::from_millis(300));
                change();
                lock.unlock().unwrap();
                done.join().unwrap()
            });
            assert!(e.contains("b.tex"), "{e}");
            assert_eq!(s.read("a.tex"), "x");
            assert_eq!(s.read("b.tex"), kept);
        };
        meanwhile(
            &|| std::fs::write(s.dir.join("b.tex"), "x late").unwrap(),
            "x late",
        );
        #[cfg(unix)]
        {
            live::touch(&s.p, &s.indexes, &["b.tex"]).unwrap();
            let swap = || {
                std::fs::remove_file(s.dir.join("b.tex")).unwrap();
                std::os::unix::fs::symlink(&outside, s.dir.join("b.tex")).unwrap();
            };
            std::fs::write(&outside, "x late").unwrap();
            meanwhile(&swap, "x late");
            std::fs::remove_file(s.dir.join("b.tex")).unwrap();
        }
        edit();
        live::touch(&s.p, &s.indexes, &["b.tex"]).unwrap();
        // So is a file that takes no writes, before the others are written.
        // (Root writes it anyway.)
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let abs = s.dir.join("b.tex");
            let mode = |m| std::fs::set_permissions(&abs, PermissionsExt::from_mode(m)).unwrap();
            mode(0o400);
            if std::fs::OpenOptions::new().write(true).open(&abs).is_err() {
                refused(&|| (), "x outside");
            }
            mode(0o600);
        }
        // A file edited since the replace wrote it is not put back.
        s.preview(&q("x"), "y");
        let (_, held) = s.plans.0.lock().unwrap().pop().unwrap();
        std::fs::write(s.dir.join("a.tex"), "y edited").unwrap();
        std::fs::write(s.dir.join("b.tex"), "y outside").unwrap();
        let p = &s.p;
        let state = put_back(p, &s.own, &held.files.iter().collect::<Vec<_>>());
        assert!(state.contains("but for a.tex, whose"), "{state}");
        assert_eq!(s.read("a.tex"), "y edited");
        assert_eq!(s.read("b.tex"), "x outside");
    }

    #[test]
    fn open_buffers_come_back_as_edits_and_join_the_batch() {
        let s = &session("rp-open", &[("a.tex", "x on disk"), ("b.tex", "x")]);
        live::overlay(
            &s.indexes,
            s.p.id,
            Utf8UnixPath::new("a.tex"),
            Some("x unsaved".into()),
        )
        .unwrap();
        let p = s.preview(&q("x"), "y");
        // The same file however the caller spells it.
        let open = [fs::project_path("./a.tex").unwrap()];
        let a = s.apply(&p.token, &open).unwrap();
        assert_eq!(a.written, ["b.tex"]);
        assert_eq!(
            a.edits,
            [BufferEdit {
                rel: "a.tex".into(),
                text: "y unsaved".into()
            }]
        );
        assert_eq!(s.read("a.tex"), "x on disk");
        // Undo hands the open file's prior text back and leaves its disk alone.
        let undone = s.undo(&a.batch, &open).unwrap();
        assert_eq!(undone.restored.len(), 1);
        assert_eq!(s.read("b.tex"), "x");
        assert_eq!(
            undone.edits,
            [BufferEdit {
                rel: "a.tex".into(),
                text: "x unsaved".into()
            }]
        );
        assert_eq!(s.read("a.tex"), "x on disk");
        assert!(s.undo("b999", &[]).is_err());
        // With every file open nothing on disk is replaced, so a history that
        // cannot be written does not matter.
        let history = s.p.dirs.data().join("maleficium-history");
        let lock = history.join(s.p.id.to_string()).join("lock");
        std::fs::remove_file(&lock).unwrap();
        std::fs::create_dir(&lock).unwrap();
        let open = ["a.tex", "b.tex"].map(|f| fs::project_path(f).unwrap());
        assert_eq!(s.undo(&a.batch, &open).unwrap().edits.len(), 2);
        assert!(s.undo(&a.batch, &[]).is_err());
    }

    #[test]
    fn plans_are_bounded() {
        let s = &session("rp-bounded", &[("a.tex", "x")]);
        for _ in 0..MAX_PLANS + 3 {
            s.preview(&q("x"), "y");
        }
        assert_eq!(s.plans.0.lock().unwrap().len(), MAX_PLANS);
        // So is what one holds of a very long line, each match in its context.
        let line = format!("{}x{}", "a".repeat(3_000), "é".repeat(1_500)).repeat(200);
        std::fs::write(s.dir.join("a.tex"), &line).unwrap();
        let p = s.preview(&q("x"), &"y".repeat(5_000));
        assert_eq!((p.replacements, p.files[0].hunks.len()), (200, 200));
        assert!(line.len() > 1_000_000);
        let reply = serde_json::to_string(&p).unwrap().len();
        assert!(reply < 200_000, "{reply} bytes");
        let h = &p.files[0].hunks[1];
        assert_eq!((h.col, h.old.as_str()), (7_501, "x"));
        assert!(h.pre.ends_with('a') && h.post.starts_with('é') && h.new.starts_with('y'));
        assert!(h.new.ends_with("y…"), "a cut text says so");
        let whole = Query {
            regex: true,
            ..q("a+x")
        };
        let p = s.preview(&whole, "");
        let h = &p.files[0].hunks[0];
        assert!(h.old.ends_with("a…") && h.new.is_empty() && h.post.is_empty());
    }
}
