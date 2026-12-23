//! Saves and replaces on a disk that takes no more: the cap on file size
//! stands in for it, and holds for the whole process, so this is one test.
#![cfg(unix)]

use maleficium_core::{Core, CoreConfig, EngineCfg, fs, history, os_dirs, replace};
use maleficium_index::search::Query;
use std::path::Path;
use typed_path::Utf8UnixPath;

/// Caps the size of every file this process writes.
fn cap(bytes: libc::rlim_t) {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: both calls get a valid rlimit; the ignored signal has no handler.
    unsafe {
        libc::signal(libc::SIGXFSZ, libc::SIG_IGN);
        assert_eq!(libc::getrlimit(libc::RLIMIT_FSIZE, &mut limit), 0);
        limit.rlim_cur = bytes.min(limit.rlim_max);
        assert_eq!(libc::setrlimit(libc::RLIMIT_FSIZE, &limit), 0);
    }
}

#[test]
fn a_failed_write_keeps_the_old_text_in_history_or_on_disk() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("full-disk");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("proj")).unwrap();
    let cx = &Core::new(CoreConfig {
        dirs: os_dirs(Some(&dir.join("data"))),
        engine: EngineCfg::default(),
        mode: maleficium_core::session::SessionMode::Private,
    });
    let root = dir.join("proj");
    let (_, id) = fs::grant_project(cx, &root.to_string_lossy()).unwrap();
    let rel = Utf8UnixPath::new;
    let read = |name: &str| std::fs::read(root.join(name)).unwrap();
    let revisions = |name: &str| -> Vec<Vec<u8>> {
        history::list(cx, &id, rel(name))
            .iter()
            .map(|r| history::get(cx, &id, rel(name), &r.rev).unwrap())
            .collect()
    };
    let old = vec![b'o'; 50_000];
    let new = vec![b'n'; 150_000];

    // A save: the new text is cut off, the old one is in history.
    std::fs::write(root.join("s.txt"), &old).unwrap();
    cap(100_000);
    let e = fs::save(cx, &id, rel("s.txt"), &new, Some(&old)).unwrap_err();
    assert!(e.ends_with("the text it held is in history"), "{e}");
    assert_eq!(read("s.txt"), new[..100_000]);
    assert_eq!(revisions("s.txt"), [old.as_slice()]);

    // A replace: the file that fails and the one written before it are put
    // back.
    let grows = format!("x{}", "b".repeat(99_000));
    std::fs::write(root.join("a.tex"), "x").unwrap();
    std::fs::write(root.join("b.tex"), &grows).unwrap();
    let replace = || {
        let q = Query {
            pattern: "x".into(),
            ..Default::default()
        };
        let plan = replace::preview(cx, &id, &q, &"y".repeat(2_000), None).unwrap();
        assert_eq!(plan.files.len(), 2);
        replace::apply(cx, &id, &plan.token, &[]).unwrap_err()
    };
    let e = replace();
    assert!(
        e.contains("b.tex") && e.ends_with("nothing replaced"),
        "{e}"
    );
    assert_eq!(read("a.tex"), b"x");
    assert_eq!(read("b.tex"), grows.as_bytes());

    // One too big to put back is named; its text is in history.
    cap(libc::RLIM_INFINITY);
    let held = format!("x{}", "b".repeat(150_000));
    fs::save(cx, &id, rel("b.tex"), held.as_bytes(), None).unwrap();
    cap(100_000);
    let e = replace();
    cap(libc::RLIM_INFINITY);
    assert!(
        e.ends_with("could not put back b.tex, whose text is in history"),
        "{e}"
    );
    assert_eq!(read("a.tex"), b"x");
    assert_eq!(revisions("b.tex")[0], held.as_bytes());
}
