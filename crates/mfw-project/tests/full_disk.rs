//! Saves, replaces and exports on a disk that takes no more: the cap on file size
//! stands in for it, and holds for the whole process, so this is one test.
#![cfg(unix)]

use mfw_project::live::Indexes;
use mfw_project::replace::{self, Plans};
use mfw_project::watch::OwnWrites;
use mfw_project::{Dirs, Roots, export, fs, history, outputs};
use mfw_structure::search::Query;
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
fn a_failed_write_keeps_the_old_text() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("full-disk");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("proj")).unwrap();
    let roots = Roots::new(Dirs::under(&dir.join("data")));
    let root = dir.join("proj");
    let id = roots.open(&root.to_string_lossy()).unwrap();
    let (p, own) = (&roots.project(id).unwrap(), &OwnWrites::default());
    let (indexes, plans) = (&Indexes::default(), &Plans::default());
    let rel = Utf8UnixPath::new;
    let read = |name: &str| std::fs::read(root.join(name)).unwrap();
    let revisions = |name: &str| -> Vec<Vec<u8>> {
        history::list(p, rel(name))
            .iter()
            .map(|r| history::get(p, rel(name), &r.rev).unwrap())
            .collect()
    };
    let old = vec![b'o'; 50_000];
    let new = vec![b'n'; 150_000];

    // A save: the file gets its old text back, and saves again with room.
    std::fs::write(root.join("s.txt"), &old).unwrap();
    cap(100_000);
    let e = fs::save(p, own, rel("s.txt"), &new, Some(&old)).unwrap_err();
    assert!(e.contains("it holds its old text: s.txt"), "{e}");
    assert_eq!(read("s.txt"), old);
    assert_eq!(revisions("s.txt"), [old.as_slice()]);
    // One that made the file leaves none.
    assert!(fs::save(p, own, rel("n.txt"), &new, None).is_err());
    assert!(!root.join("n.txt").exists());
    // An old text too big for the disk and for history is said to be gone.
    let big = vec![b'o'; 150_000];
    cap(libc::RLIM_INFINITY);
    std::fs::write(root.join("g.txt"), &big).unwrap();
    cap(100_000);
    let e = fs::save(p, own, rel("g.txt"), &new, Some(&big)).unwrap_err();
    assert!(e.contains("its old text is gone: g.txt"), "{e}");
    cap(libc::RLIM_INFINITY);
    fs::save(p, own, rel("s.txt"), &new, Some(&old)).unwrap();
    cap(100_000);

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
        let plan = replace::preview(p, indexes, plans, &q, &"y".repeat(2_000), None).unwrap();
        assert_eq!(plan.files.len(), 2);
        replace::apply(p, indexes, own, plans, &plan.token, &[], &[]).unwrap_err()
    };
    let e = replace();
    assert!(
        e.contains("it holds its old text: b.tex")
            && e.ends_with("; the files before it are put back"),
        "{e}"
    );
    assert_eq!(read("a.tex"), b"x");
    assert_eq!(read("b.tex"), grows.as_bytes());

    // One too big to put back is named; its text is in history.
    cap(libc::RLIM_INFINITY);
    let held = format!("x{}", "b".repeat(150_000));
    fs::save(
        p,
        own,
        rel("b.tex"),
        held.as_bytes(),
        Some(grows.as_bytes()),
    )
    .unwrap();
    cap(100_000);
    let e = replace();
    cap(libc::RLIM_INFINITY);
    assert!(
        e.contains("its text is in history: b.tex")
            && e.ends_with("; the files before it are put back"),
        "{e}"
    );
    assert_eq!(read("a.tex"), b"x");
    assert_eq!(revisions("b.tex")[0], held.as_bytes());

    // An export over an earlier one, which stays, with nothing beside it.
    let o = outputs::outputs_of(p, rel("s.txt")).unwrap();
    std::fs::create_dir_all(&o.outdir).unwrap();
    let whole = [&new[..], b"%%EOF"].concat();
    std::fs::write(o.outdir.join(&o.pdf_name), whole).unwrap();
    let out = dir.join("exports");
    std::fs::create_dir_all(&out).unwrap();
    let to = |name: &str| {
        let path = out.join(name);
        std::fs::write(&path, "earlier").unwrap();
        path.to_string_lossy().into_owned()
    };
    let (pdf, zip) = (to("p.pdf"), to("p.zip"));
    cap(100_000);
    let failed = [
        export::pdf(p, rel("s.txt"), &pdf, true).map(|_| ()),
        export::zip(p, &zip, true).map(|_| ()),
    ];
    cap(libc::RLIM_INFINITY);
    for (path, e) in [&pdf, &zip].into_iter().zip(failed) {
        assert!(e.unwrap_err().contains("cannot write"));
        assert_eq!(std::fs::read(path).unwrap(), b"earlier");
    }
    assert_eq!(std::fs::read_dir(&out).unwrap().count(), 2);
}
