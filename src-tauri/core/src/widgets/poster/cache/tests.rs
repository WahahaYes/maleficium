use super::*;
use crate::widgets::widgets;

const REAL_PDF: &[u8] = include_bytes!("../../../../testdata/interactive/main.pdf");
const REAL_SIDECAR: &str = include_str!("../../../../testdata/interactive/main.mfw");
const GLB: &[u8] = include_bytes!("../../../../../../e2e/fixtures/interactive/models/mesh.glb");
const SPEC: &[u8] =
    include_bytes!("../../../../../../e2e/fixtures/interactive/charts/ablation.vl.json");
const CLIP: &[u8] = include_bytes!("../../../../../../e2e/fixtures/interactive/media/clip.mp4");

/// The real compile's pdf and sidecar, with the model's and the chart's
/// explicit posters dropped (so the cache provides them), in a fresh
/// project. Returns the root id and the root.
fn project(cx: &Core, name: &str) -> (String, PathBuf) {
    let dir = crate::test_scratch::dir(&format!("cache-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    for (rel, bytes) in [
        ("main.tex", &b"x"[..]),
        ("models/mesh.glb", GLB),
        ("charts/ablation.vl.json", SPEC),
        ("media/clip.mp4", CLIP),
        ("widgets/demo/index.html", b"<p>hi</p>"),
    ] {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }
    let root = dunce::canonicalize(&dir).unwrap();
    let id = format!("cache-{name}");
    crate::fs::grant_root(cx, &id, &root.to_string_lossy()).unwrap();
    let o = crate::outputs::outputs_of(cx, &id, Utf8UnixPath::new("main.tex")).unwrap();
    let _ = std::fs::remove_dir_all(&o.outdir);
    std::fs::create_dir_all(&o.outdir).unwrap();
    std::fs::write(o.outdir.join(&o.pdf_name), REAL_PDF).unwrap();
    let side = REAL_SIDECAR
        .replace("|figures/mesh.png|", "||")
        .replace("|figures/chart.png|", "||");
    std::fs::write(o.outdir.join("main.mfw"), side).unwrap();
    (id, root)
}

fn set_sidecar(cx: &Core, id: &str, f: impl Fn(String) -> String) {
    let o = crate::outputs::outputs_of(cx, id, Utf8UnixPath::new("main.tex")).unwrap();
    let p = o.outdir.join("main.mfw");
    let s = std::fs::read_to_string(&p).unwrap();
    std::fs::write(&p, f(s)).unwrap();
}

/// The fake engine's script for the poster child: render every job.
const RENDER: &str = r#"{"render-posters": [{"render": true}]}"#;

/// A core whose poster child is the fake engine, scripted by each
/// project's `fake-engine.jsonl` (the child runs in the main file's
/// folder), on dirs of its own.
fn fake_core(name: &str) -> Core {
    Core::new(crate::CoreConfig {
        dirs: private_dirs(name),
        engine: crate::EngineCfg::default(),
        poster_exe: Some(crate::testing::fake_engine()),
    })
}

/// A project of [`project`] whose poster child plays `script`.
fn scripted(cx: &Core, name: &str, script: &str) -> (String, PathBuf) {
    let (id, root) = project(cx, name);
    std::fs::write(root.join("fake-engine.jsonl"), script).unwrap();
    (id, root)
}

/// How many times the poster child ran.
fn runs(root: &Path) -> usize {
    std::fs::read_to_string(root.join("fake-engine.count-render-posters"))
        .map_or(0, |n| n.trim().parse().unwrap())
}

/// The widgets the lines say were rendered, sorted.
fn rendered(lines: &[String]) -> Vec<String> {
    let mut out: Vec<String> = lines
        .iter()
        .filter_map(|l| l.strip_prefix("poster ")?.split_once(": rendered"))
        .map(|(id, _)| id.to_string())
        .collect();
    out.sort();
    out
}

/// One poster pass over `id`'s main.tex: what it did, and its lines.
fn pass(cx: &Core, id: &str) -> (PosterPass, Vec<String>) {
    let mut lines = Vec::new();
    let done = poster_pass(
        cx,
        id,
        Utf8UnixPath::new("main.tex"),
        &CancelToken::new(),
        &mut |l| lines.push(l),
    );
    (done, lines)
}

fn run_before(cx: &Core, id: &str) -> Vec<String> {
    pass(cx, id).1
}

fn run_after(cx: &Core, id: &str) -> Vec<String> {
    let mut lines = Vec::new();
    after_compile(
        cx,
        id,
        Utf8UnixPath::new("main.tex"),
        &paper_of(cx, id),
        &mut |l| lines.push(l),
    );
    lines
}

/// The compiled paper of `main.tex`.
fn paper_of(cx: &Core, id: &str) -> crate::widgets::Paper {
    read(cx, id, Utf8UnixPath::new("main.tex")).unwrap()
}

/// The runtime users of `main.tex`'s widgets.
fn users_of(cx: &Core, id: &str) -> BTreeMap<String, Users> {
    widget_approval::runtime_users(&paper_of(cx, id).widgets)
}

fn base() -> (Vec<(String, String)>, Vec<KeySource>) {
    (
        vec![
            ("height".into(), "113.81102pt".into()),
            ("size".into(), "320x240".into()),
        ],
        vec![("model".into(), "models/mesh.glb".into(), b"glb".to_vec())],
    )
}

#[test]
fn the_key_is_stable_for_the_same_input() {
    let (o, s) = base();
    let a = digest("model", "model@1", "<doc>", &o, &s, "--m-a:1;");
    assert_eq!(a, digest("model", "model@1", "<doc>", &o, &s, "--m-a:1;"));
    assert_eq!(a.len(), 64);
    assert!(is_key(&a));
    // Options are a set: their order in the record does not matter.
    let mut rev = o.clone();
    rev.reverse();
    assert_eq!(a, digest("model", "model@1", "<doc>", &rev, &s, "--m-a:1;"));
}

#[test]
fn any_change_to_options_sources_runtime_or_theme_changes_the_key() {
    let (o, s) = base();
    let a = digest("model", "model@1", "<doc>", &o, &s, "t");
    let mut opt = o.clone();
    opt[1].1 = "640x480".into();
    let mut added = o.clone();
    added.push(("background".into(), "#ffffff".into()));
    let mut bytes = s.clone();
    bytes[0].2 = b"glB".to_vec();
    let mut path = s.clone();
    path[0].1 = "models/other.glb".into();
    let mut role = s.clone();
    role[0].0 = "spec".into();
    for (what, b) in [
        (
            "option value",
            digest("model", "model@1", "<doc>", &opt, &s, "t"),
        ),
        (
            "added option",
            digest("model", "model@1", "<doc>", &added, &s, "t"),
        ),
        (
            "source bytes",
            digest("model", "model@1", "<doc>", &o, &bytes, "t"),
        ),
        (
            "source path",
            digest("model", "model@1", "<doc>", &o, &path, "t"),
        ),
        (
            "source role",
            digest("model", "model@1", "<doc>", &o, &role, "t"),
        ),
        (
            "runtime name",
            digest("model", "model@2", "<doc>", &o, &s, "t"),
        ),
        (
            "runtime bytes",
            digest("model", "model@1", "<doc2>", &o, &s, "t"),
        ),
        ("theme", digest("model", "model@1", "<doc>", &o, &s, "u")),
        ("type", digest("chart", "model@1", "<doc>", &o, &s, "t")),
    ] {
        assert_ne!(a, b, "{what}");
    }
    // Length prefixes: moving a character across a field boundary is a
    // different input.
    let x = digest(
        "model",
        "model@1",
        "<doc>",
        &[("ab".into(), "c".into())],
        &s,
        "t",
    );
    let y = digest(
        "model",
        "model@1",
        "<doc>",
        &[("a".into(), "bc".into())],
        &s,
        "t",
    );
    assert_ne!(x, y);
}

#[test]
fn a_widgets_key_follows_its_source_bytes_and_options() {
    let cx = &Core::default();
    let (id, root) = project(cx, "key");
    let key = |cx: &Core| {
        let l = widgets(cx, &id, Utf8UnixPath::new("main.tex")).unwrap();
        let w = l.widgets.iter().find(|w| w.id == "fig-mesh").unwrap();
        poster_key(cx, &id, Utf8UnixPath::new("main.tex"), w, &Theme::house()).unwrap()
    };
    let a = key(cx);
    assert_eq!(a, key(cx));
    std::fs::write(root.join("models/mesh.glb"), [GLB, b"!"].concat()).unwrap();
    let b = key(cx);
    assert_ne!(a, b);
    set_sidecar(cx, &id, |s| {
        s.replace("|height=170.71652pt|", "|height=170.71652pt,size=320x240|")
    });
    assert_ne!(b, key(cx));
}

#[test]
fn the_map_round_trips_and_refuses_what_tex_would_reread() {
    let key = "0123456789abcdef".repeat(4);
    let e = vec![MapEntry {
        id: "fig-mesh".into(),
        guard:
            "model@1|model=models/mesh_v2.glb|height=170.71652pt,camera=1 0 0 1,size=,background="
                .into(),
        key: key.clone(),
    }];
    let text = map_text("main.tex", &e);
    assert!(text.starts_with("% Maleficium poster map for main.tex"));
    assert!(text.contains(&format!(
        "\\mfw@postermap{{fig-mesh}}{{model@1|model=models/mesh_v2.glb|height=170.71652pt,camera=1 0 0 1,size=,background=}}{{{key}}}\n"
    )));
    assert_eq!(parse_map(&text), e);
    assert!(parse_map("\\mfw@postermap{a}{b}{not-a-key}").is_empty());
    for bad in ["a\\b", "a{b", "a}b", "a%b", "a#b", "a^^b", "a\nb"] {
        assert!(!tex_safe(bad), "{bad}");
    }
    assert!(tex_safe(
        "model@1|model=a b/c_d.glb|height=1pt,camera=1 -2e3 +4"
    ));
    assert_eq!(fold_spaces("camera=0.7  0 \t 1 "), "camera=0.7 0 1 ");
}

#[test]
fn the_readme_is_written_once_and_never_replaced() {
    let dir = crate::test_scratch::dir("cache-readme");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let c = Cache::at(&dir);
    c.ensure().unwrap();
    assert!(write_readme(&c).unwrap());
    let path = c.dir.join("README.md");
    let text = std::fs::read_to_string(&path).unwrap();
    for want in [
        "safe to delete",
        "commit",
        "renders the posters",
        "100 MiB",
        CAP_ENV,
    ] {
        assert!(text.contains(want), "{want}");
    }
    std::fs::write(&path, "my notes").unwrap();
    assert!(!write_readme(&c).unwrap());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "my notes");
}

#[cfg(unix)]
#[test]
fn a_linked_cache_folder_is_refused() {
    let dir = crate::test_scratch::dir("cache-link");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("elsewhere")).unwrap();
    std::os::unix::fs::symlink(dir.join("elsewhere"), dir.join(CACHE_DIR)).unwrap();
    let c = Cache::at(&dir);
    assert!(c.ensure().unwrap_err().contains("not a folder"));
    assert!(!c.present());
    assert!(!dir.join("elsewhere").join(POSTERS_DIR).exists());
}

fn poster(c: &Cache, key: &str, len: usize, age_s: u64) {
    let p = c.png(key);
    std::fs::write(&p, vec![0u8; len]).unwrap();
    let t = std::time::SystemTime::now() - std::time::Duration::from_secs(age_s);
    std::fs::File::options()
        .write(true)
        .open(&p)
        .unwrap()
        .set_modified(t)
        .unwrap();
}

fn k(c: char) -> String {
    c.to_string().repeat(64)
}

#[test]
fn collect_drops_orphans_and_keeps_what_maps_use() {
    let dir = crate::test_scratch::dir("cache-gc");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let c = Cache::at(&dir);
    c.ensure().unwrap();
    std::fs::write(dir.join("other.tex"), "x").unwrap();
    for ch in ['a', 'b', 'c', 'd'] {
        poster(&c, &k(ch), 10, 0);
    }
    let other = |key: String| MapEntry {
        id: "w".into(),
        guard: "g".into(),
        key,
    };
    std::fs::write(c.map("other"), map_text("other.tex", &[other(k('b'))])).unwrap();
    std::fs::write(c.map("gone"), map_text("gone.tex", &[other(k('c'))])).unwrap();
    std::fs::write(c.posters.join("x.png.part"), "half").unwrap();
    std::fs::write(c.posters.join("notes.txt"), "mine").unwrap();
    let keep = BTreeSet::from([k('a')]);
    let g = collect(&c, &dir, "main", &keep, DEFAULT_CAP_BYTES).unwrap();
    // c was only used by the map of a main file that no longer exists.
    assert_eq!(g.orphans, vec![k('c'), k('d')]);
    assert!(g.evicted.is_empty());
    assert_eq!(g.bytes, 20);
    assert!(c.png(&k('a')).is_file() && c.png(&k('b')).is_file());
    assert!(!c.map("gone").exists() && c.map("other").exists());
    assert!(!c.posters.join("x.png.part").exists());
    assert!(
        c.posters.join("notes.txt").exists(),
        "only cache files are touched"
    );
}

#[test]
fn collect_evicts_the_oldest_beyond_the_cap_but_never_the_current_paper() {
    let dir = crate::test_scratch::dir("cache-cap");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let c = Cache::at(&dir);
    c.ensure().unwrap();
    std::fs::write(dir.join("other.tex"), "x").unwrap();
    // Old, older, oldest: all used by another main; a is this paper's.
    poster(&c, &k('a'), 100, 1000);
    poster(&c, &k('b'), 100, 10);
    poster(&c, &k('c'), 100, 20);
    poster(&c, &k('d'), 100, 30);
    let entries: Vec<MapEntry> = ['b', 'c', 'd']
        .iter()
        .map(|ch| MapEntry {
            id: format!("w{ch}"),
            guard: "g".into(),
            key: k(*ch),
        })
        .collect();
    std::fs::write(c.map("other"), map_text("other.tex", &entries)).unwrap();
    let keep = BTreeSet::from([k('a')]);
    let g = collect(&c, &dir, "main", &keep, 250).unwrap();
    assert_eq!(g.evicted, vec![k('d'), k('c')]);
    assert_eq!(g.bytes, 200);
    assert!(c.png(&k('a')).is_file() && c.png(&k('b')).is_file());
    // Over the cap with only this paper's posters left: they stay.
    let g = collect(&c, &dir, "main", &BTreeSet::from([k('a'), k('b')]), 50).unwrap();
    assert!(g.evicted.is_empty());
    assert_eq!(g.bytes, 200);
}

#[test]
fn the_cap_comes_from_the_environment_in_mib() {
    // Read-only check of the parse; the variable is not set in tests.
    if std::env::var_os(CAP_ENV).is_none() {
        assert_eq!(cap_bytes(), DEFAULT_CAP_BYTES);
    }
}

#[test]
fn a_pass_renders_what_is_missing_once_and_maps_it() {
    let cx = &fake_core("before");
    let (id, root) = scripted(cx, "before", RENDER);
    let lines = run_before(cx, &id);
    // The model and the chart lack posters; video, html and table never
    // come from the cache.
    assert_eq!(rendered(&lines), ["fig-chart", "fig-mesh"], "{lines:?}");
    assert_eq!(runs(&root), 1, "one child for the pass");
    let c = Cache::at(&root);
    assert!(c.dir.join("README.md").is_file());
    let map = std::fs::read_to_string(c.map("main")).unwrap();
    let m = parse_map(&map);
    assert_eq!(
        m.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(),
        ["fig-mesh", "fig-chart"]
    );
    assert_eq!(
        m[0].guard,
        "model@1|model=models/mesh.glb|height=170.71652pt"
    );
    assert!(m.iter().all(|e| c.png(&e.key).is_file()));
    assert!(
        lines
            .iter()
            .any(|l| l == "posters: 0 cached, 2 rendered, 0 placeholder"),
        "{lines:?}"
    );

    // Unchanged: nothing renders again and the map is not rewritten.
    let stamp = std::fs::metadata(c.map("main"))
        .unwrap()
        .modified()
        .unwrap();
    let lines = run_before(cx, &id);
    assert_eq!(runs(&root), 1, "{lines:?}");
    assert_eq!(
        std::fs::metadata(c.map("main"))
            .unwrap()
            .modified()
            .unwrap(),
        stamp
    );
    assert!(
        lines
            .iter()
            .any(|l| l == "posters: 2 cached, 0 rendered, 0 placeholder"),
        "{lines:?}"
    );

    // Deleted: it all comes back.
    std::fs::remove_dir_all(&c.dir).unwrap();
    assert_eq!(rendered(&run_before(cx, &id)).len(), 2);
    assert_eq!(runs(&root), 2);
    assert!(c.present() && c.map("main").is_file());
}

#[test]
fn a_video_gets_an_auto_poster_only_when_it_names_a_moment() {
    let cx = &fake_core("video-at");
    let (id, root) = scripted(cx, "video-at", RENDER);
    set_sidecar(cx, &id, |s| s.replace("|figures/clip.png|", "||"));
    let lines = run_before(cx, &id);
    assert!(!rendered(&lines).contains(&"fig-clip".to_string()));
    set_sidecar(cx, &id, |s| {
        s.replace("remote=,sha256=|", "remote=,sha256=,at=1|")
    });
    let lines = run_before(cx, &id);
    assert_eq!(rendered(&lines), ["fig-clip"], "{lines:?}");
    let m = parse_map(&std::fs::read_to_string(Cache::at(&root).map("main")).unwrap());
    let clip = m.iter().find(|e| e.id == "fig-clip").expect("mapped");
    assert_eq!(
        clip.guard,
        "video@1|video=media/clip.mp4|height=142.26378pt,remote=,sha256=,at=1"
    );
}

#[test]
fn a_pass_reports_what_it_rendered_and_whether_the_map_changed() {
    // The compile runs the engine again when either is set, so the pdf
    // shows posters that were new in the compile just finished.
    let cx = &fake_core("count");
    let (id, _root) = scripted(cx, "count", RENDER);
    let (first, lines) = pass(cx, &id);
    assert_eq!((first.rendered, first.map_changed), (2, true));
    assert!(
        lines.iter().any(|l| l == "rendering 2 posters"),
        "{lines:?}"
    );
    let (again, lines) = pass(cx, &id);
    assert_eq!((again.rendered, again.map_changed), (0, false));
    assert!(
        !lines.iter().any(|l| l.starts_with("rendering")),
        "{lines:?}"
    );
}

#[test]
fn a_failed_render_does_not_ask_for_another_compile() {
    let cx = &fake_core("nocount");
    let (id, root) = scripted(
        cx,
        "nocount",
        r#"{"render-posters": [{"out": "Gtk-WARNING: noise"}, {"error": "widget fig-mesh: boom"}, {"out": "{}"}, {"png": "nope.png"}]}"#,
    );
    let (done, lines) = pass(cx, &id);
    assert_eq!((done.rendered, done.map_changed), (0, false));
    let failed: Vec<&str> = done.failed.iter().map(|f| f.widget.as_str()).collect();
    assert_eq!(failed, ["fig-mesh", "fig-chart"]);
    assert_eq!(done.failed[0].why, "boom", "the widget prefix is dropped");
    assert!(lines.iter().any(|l| l.ends_with("boom")), "{lines:?}");
    assert!(
        lines.iter().any(|l| l.contains("cannot read")),
        "the child's error reaches the compile past its noise lines: {lines:?}"
    );
    let map = std::fs::read_to_string(Cache::at(&root).map("main")).unwrap();
    assert!(parse_map(&map).is_empty(), "nothing is mapped");
}

#[test]
fn nothing_is_written_without_a_compile_or_without_auto_posters() {
    let cx = &fake_core("quiet");
    let (id, root) = scripted(cx, "quiet", RENDER);
    // Every widget gives its own poster.
    let o = crate::outputs::outputs_of(cx, &id, Utf8UnixPath::new("main.tex")).unwrap();
    std::fs::write(o.outdir.join("main.mfw"), REAL_SIDECAR).unwrap();
    run_before(cx, &id);
    run_after(cx, &id);
    assert!(!root.join(CACHE_DIR).exists());
    // Never compiled: no widget list, nothing to do.
    std::fs::remove_dir_all(&o.outdir).unwrap();
    run_before(cx, &id);
    assert!(!root.join(CACHE_DIR).exists());
    assert_eq!(runs(&root), 0);
}

#[test]
fn an_edited_widget_keeps_no_stale_entry_and_after_compile_collects() {
    let cx = &fake_core("after");
    let (id, root) = scripted(cx, "after", RENDER);
    run_before(cx, &id);
    let c = Cache::at(&root);
    let before: Vec<MapEntry> = parse_map(&std::fs::read_to_string(c.map("main")).unwrap());
    // The compile changed the chart's options: its old poster is unused.
    set_sidecar(cx, &id, |s| {
        s.replace("|height=142.26378pt|Ablation", "|height=100pt|Ablation")
    });
    let lines = run_after(cx, &id);
    let after = parse_map(&std::fs::read_to_string(c.map("main")).unwrap());
    assert_eq!(after.len(), 1, "the chart has no poster for its new record");
    assert_eq!(after[0], before[0]);
    let chart = &before[1];
    assert!(!c.png(&chart.key).exists(), "{lines:?}");
    assert!(
        lines
            .iter()
            .any(|l| l == "posters: removed 1 unused, 0 over the cap"),
        "{lines:?}"
    );
}

#[test]
fn cached_poster_names_the_file_only_once_it_exists() {
    let cx = &fake_core("cached");
    let (id, _root) = scripted(cx, "cached", RENDER);
    let l = widgets(cx, &id, Utf8UnixPath::new("main.tex")).unwrap();
    let mesh = l.widgets.iter().find(|w| w.id == "fig-mesh").unwrap();
    let demo = l.widgets.iter().find(|w| w.id == "fig-demo").unwrap();
    assert!(
        cached_poster(
            cx,
            &id,
            Utf8UnixPath::new("main.tex"),
            mesh,
            &Theme::house(),
            &users_of(cx, &id)
        )
        .is_none()
    );
    run_before(cx, &id);
    let p = cached_poster(
        cx,
        &id,
        Utf8UnixPath::new("main.tex"),
        mesh,
        &Theme::house(),
        &users_of(cx, &id),
    )
    .unwrap();
    assert!(p.ends_with(format!(
        "{CACHE_DIR}/{POSTERS_DIR}/{}.png",
        poster_key(cx, &id, Utf8UnixPath::new("main.tex"), mesh, &Theme::house()).unwrap()
    )));
    assert!(
        cached_poster(
            cx,
            &id,
            Utf8UnixPath::new("main.tex"),
            demo,
            &Theme::house(),
            &users_of(cx, &id)
        )
        .is_none()
    );
}

#[test]
fn without_a_poster_exe_posters_stay_placeholders() {
    let cx = &Core::default();
    let (id, root) = project(cx, "noproc");
    let (done, lines) = pass(cx, &id);
    assert!(
        lines.iter().any(|l| l
            == "posters: 2 not rendered: no poster renderer beside this program; placeholders stay"),
        "{lines:?}"
    );
    assert!(
        done.failed.len() == 2
            && done
                .failed
                .iter()
                .all(|f| f.why == "no poster renderer beside this program"),
        "each widget left with a placeholder says why: {:?}",
        done.failed
    );
    assert!(parse_map(&std::fs::read_to_string(Cache::at(&root).map("main")).unwrap()).is_empty());
}

#[test]
fn a_hanging_child_is_killed_at_the_jobs_time_limit() {
    let cx = &fake_core("hang");
    let (id, root) = scripted(
        cx,
        "hang",
        concat!(
            r#"{"render-posters": [{"hang": "pipes-open"}]}"#,
            "\n",
            r#"{"render-posters": [{"render": true}]}"#
        ),
    );
    // fig-chart on hang@1, a test runtime that never answers init.
    set_sidecar(cx, &id, |s| {
        s.replace(
            "widget|fig-chart|chart|chart@1|||house||spec=charts/ablation.vl.json|",
            "widget|fig-chart|custom|hang@1|||house||primary=charts/ablation.csv|",
        )
    });
    std::fs::write(root.join("charts/ablation.csv"), "1,2\n").unwrap();
    crate::test_scratch::copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/runtimes/hang@1"),
        &root.join("runtimes/hang@1"),
    );
    let paper = read(cx, &id, Utf8UnixPath::new("main.tex")).unwrap();
    let (list, theme) = (paper.list(), paper.theme);
    let w = list.widgets.iter().find(|w| w.id == "fig-chart").unwrap();
    let users = widget_approval::runtime_users(&list.widgets)
        .remove("hang@1")
        .unwrap();
    let digest = widget_approval::Reader(cx)
        .check(&id, "hang@1", &users)
        .unwrap()
        .snapshot
        .digest;
    widget_approval::Writer(cx)
        .decide(&widget_approval::RuntimeDecisionParams {
            root_id: id.clone(),
            main_rel: "main.tex".into(),
            runtime: "hang@1".into(),
            digest,
            decision: widget_approval::RuntimeDecision::Approved,
        })
        .unwrap();
    let Keyed::Key(key, judged) = keyed(
        cx,
        &id,
        Utf8UnixPath::new("main.tex"),
        w,
        &theme,
        &users_of(cx, &id),
    )
    .unwrap() else {
        panic!("approved, keyed");
    };
    let mut jobs = super::super::jobs(
        cx,
        &id,
        Utf8UnixPath::new("main.tex"),
        (w, &theme),
        &key,
        judged.as_deref(),
    )
    .unwrap();
    assert!(jobs[0].document.contains("for (;;) {}"));
    assert_eq!(jobs.len(), 2, "a proposal renders in both modes");
    assert!(
        jobs.iter()
            .all(|j| j.timeout_ms == super::super::CUSTOM_TIMEOUT_MS)
    );
    // The child hangs: it is killed once the jobs' limits and the slack
    // run out, and every job says so.
    for j in &mut jobs {
        j.timeout_ms = 200;
    }
    let exe = cx.poster_exe().unwrap();
    let t0 = std::time::Instant::now();
    let out = render(cx, exe, &root, &jobs, &CancelToken::new());
    let took = t0.elapsed();
    let budget = 400 + PROCESS_SLACK_MS;
    assert!(
        took >= std::time::Duration::from_millis(budget)
            && took < std::time::Duration::from_millis(budget + 5_000),
        "{took:?}"
    );
    assert_eq!(out.len(), 2);
    for r in out {
        assert_eq!(
            r.unwrap_err(),
            PosterError::new(
                PosterCause::Timeout,
                format!("the poster child gave no answer within {budget} ms and was killed")
            )
        );
    }
    // The next child still renders.
    let out = render(cx, exe, &root, &jobs, &CancelToken::new());
    assert!(out.iter().all(Result::is_ok), "{out:?}");
}

// ---- html folders: only approved ones render, map or come from the cache --

/// Dirs no other test shares: an empty approval store of its own.
fn private_dirs(name: &str) -> crate::Dirs {
    let base = crate::test_scratch::dir(&format!("cache-{name}-appdata"));
    let _ = std::fs::remove_dir_all(&base);
    crate::Dirs::under(&base)
}

/// The user's decision on the demo's html folder at its current digest.
fn decide_html(cx: &Core, id: &str, decision: widget_approval::RuntimeDecision) {
    let users = widget_approval::Users {
        widgets: vec!["fig-demo".into()],
        ..Default::default()
    };
    let digest = widget_approval::Reader(cx)
        .check(id, "html:widgets/demo", &users)
        .unwrap()
        .snapshot
        .digest;
    widget_approval::Writer(cx)
        .decide(&widget_approval::RuntimeDecisionParams {
            root_id: id.into(),
            main_rel: "main.tex".into(),
            runtime: "html:widgets/demo".into(),
            digest,
            decision,
        })
        .unwrap();
}

#[test]
fn an_html_folder_gets_an_auto_poster_only_while_approved() {
    let cx = &fake_core("html");
    let (id, root) = scripted(cx, "html", RENDER);
    // The demo gives no poster= and loads the probe.
    set_sidecar(cx, &id, |s| s.replace("|figures/demo.png|", "||"));
    let demo = root.join("widgets/demo");
    std::fs::write(
        demo.join("index.html"),
        "<!doctype html><script src=\"probe.js\"></script>",
    )
    .unwrap();
    std::fs::write(demo.join("probe.js"), "window.p='MARKER-RAN';").unwrap();
    let before = |cx: &Core| pass(cx, &id).1;
    let demo_w = || {
        widgets(cx, &id, Utf8UnixPath::new("main.tex"))
            .unwrap()
            .widgets
            .into_iter()
            .find(|w| w.id == "fig-demo")
            .unwrap()
    };
    let c = Cache::at(&root);
    let mapped = || {
        parse_map(&std::fs::read_to_string(c.map("main")).unwrap_or_default())
            .into_iter()
            .any(|e| e.id == "fig-demo")
    };
    let approve = || decide_html(cx, &id, widget_approval::RuntimeDecision::Approved);

    // Never approved: the compile says so, nothing runs, it keeps its
    // placeholder.
    let lines = before(cx);
    assert!(
        lines.iter().any(|l| l.starts_with(
            "poster fig-demo: approval_required (never_approved): Runtime 'html:widgets/demo'"
        )),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.ends_with(", 1 awaiting approval")),
        "{lines:?}"
    );
    assert!(!rendered(&lines).contains(&"fig-demo".to_string()));
    let needed = approvals_needed(cx, &id, &paper_of(cx, &id));
    assert_eq!(needed.len(), 1, "{needed:?}");
    assert_eq!(needed[0].widget, "fig-demo");
    assert_eq!(
        needed[0].cause,
        maleficium_events::WidgetApprovalCause::NeverApproved
    );
    assert!(!mapped());
    assert!(
        cached_poster(
            cx,
            &id,
            Utf8UnixPath::new("main.tex"),
            &demo_w(),
            &Theme::house(),
            &users_of(cx, &id)
        )
        .is_none()
    );

    // Approved: it renders into the cache and is mapped.
    approve();
    let lines = before(cx);
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("poster fig-demo: rendered")),
        "{lines:?}"
    );
    assert!(mapped());
    assert!(
        approvals_needed(cx, &id, &paper_of(cx, &id)).is_empty(),
        "an approved widget asks nothing"
    );
    let png = cached_poster(
        cx,
        &id,
        Utf8UnixPath::new("main.tex"),
        &demo_w(),
        &Theme::house(),
        &users_of(cx, &id),
    )
    .unwrap();
    assert!(png.is_file());

    // Edited: its old poster stays on disk but is never used for it.
    std::fs::write(demo.join("probe.js"), "window.p='MARKER-RAN'; // v2").unwrap();
    let n = runs(&root);
    let lines = before(cx);
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("poster fig-demo: approval_required (changed_since_approval)")),
        "{lines:?}"
    );
    assert_eq!(runs(&root), n, "nothing more ran");
    assert_eq!(
        approvals_needed(cx, &id, &paper_of(cx, &id))[0].cause,
        maleficium_events::WidgetApprovalCause::ChangedSinceApproval
    );
    assert!(png.is_file(), "the old poster is still there");
    assert!(!mapped(), "a cache hit never stands in for the approval");
    assert!(
        cached_poster(
            cx,
            &id,
            Utf8UnixPath::new("main.tex"),
            &demo_w(),
            &Theme::house(),
            &users_of(cx, &id)
        )
        .is_none()
    );
    let mut lines = Vec::new();
    after_compile(
        cx,
        &id,
        Utf8UnixPath::new("main.tex"),
        &paper_of(cx, &id),
        &mut |l| lines.push(l),
    );
    assert!(!mapped(), "{lines:?}");

    // Edited back to the approved bytes: the same key again, mapped again
    // (rendered anew, since the collection above dropped the unused file).
    std::fs::write(demo.join("probe.js"), "window.p='MARKER-RAN';").unwrap();
    let lines = before(cx);
    assert!(mapped(), "{lines:?}");

    // Revoked: unmapped, cached file or not.
    decide_html(cx, &id, widget_approval::RuntimeDecision::Revoked);
    let lines = before(cx);
    assert!(!mapped(), "{lines:?}");
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("poster fig-demo: approval_required (revoked)"))
    );
}

#[test]
fn an_html_folder_with_its_own_poster_still_asks_for_approval() {
    let cx = &Core::with_dirs(private_dirs("html-explicit"));
    // The real sidecar: the demo keeps poster=figures/demo.png.
    let (id, root) = project(cx, "html-explicit");
    let needed = approvals_needed(cx, &id, &paper_of(cx, &id));
    assert_eq!(needed.len(), 1, "{needed:?}");
    assert_eq!(needed[0].widget, "fig-demo");
    assert_eq!(needed[0].path, "widgets/demo");
    assert_eq!(
        needed[0].cause,
        maleficium_events::WidgetApprovalCause::NeverApproved
    );
    decide_html(cx, &id, widget_approval::RuntimeDecision::Approved);
    assert!(approvals_needed(cx, &id, &paper_of(cx, &id)).is_empty());
    std::fs::write(root.join("widgets/demo/index.html"), "<p>edited</p>").unwrap();
    let again = approvals_needed(cx, &id, &paper_of(cx, &id));
    assert_eq!(
        again[0].cause,
        maleficium_events::WidgetApprovalCause::ChangedSinceApproval
    );
    assert_ne!(again[0].digest, needed[0].digest);
}

#[test]
fn a_custom_widget_has_no_first_party_key() {
    let cx = &Core::default();
    let (id, _root) = project(cx, "htmlkey");
    let l = widgets(cx, &id, Utf8UnixPath::new("main.tex")).unwrap();
    let demo = l.widgets.iter().find(|w| w.id == "fig-demo").unwrap();
    assert!(
        poster_key(
            cx,
            &id,
            Utf8UnixPath::new("main.tex"),
            demo,
            &Theme::house()
        )
        .unwrap_err()
        .contains("keyed by its runtime digest")
    );
}

#[test]
fn a_widgets_key_follows_the_papers_theme() {
    let cx = &Core::default();
    let (id, _root) = project(cx, "themekey");
    let l = widgets(cx, &id, Utf8UnixPath::new("main.tex")).unwrap();
    let mesh = l.widgets.iter().find(|w| w.id == "fig-mesh").unwrap();
    let cream = include_str!("../../../../testdata/theme/cream-times.mfw");
    let cream = crate::widgets::Paper::parse(cream, None).unwrap().theme;
    assert_ne!(
        poster_key(
            cx,
            &id,
            Utf8UnixPath::new("main.tex"),
            mesh,
            &Theme::house()
        )
        .unwrap(),
        poster_key(cx, &id, Utf8UnixPath::new("main.tex"), mesh, &cream).unwrap(),
        "a new page colour renders new posters"
    );
}

// ---- custom runtimes: the proposed-poster key ------------------------------

/// fig-chart as a custom widget on the heatmap sample, with no poster= of
/// its own.
const HEAT_KEY_LINE: &str = "widget|fig-chart|custom|heatmap@1|||house||primary=data/grid.csv|height=142.26378pt,scheme=div|Ablation chart";
const GRID_KEY: &str = "0,1,2,3,4,5\n1,2,3,4,5,4\n2,3,4,5,4,3\n3,4,5,4,3,2\n4,5,4,3,2,1\n";

/// The heatmap sample project with its grid source, and a private approval
/// store. Returns the core, the root id and the root.
fn custom_setup(name: &str) -> (Core, String, PathBuf) {
    let cx = Core::with_dirs(private_dirs(name));
    let (id, root) = project(&cx, name);
    let o = crate::outputs::outputs_of(&cx, &id, Utf8UnixPath::new("main.tex")).unwrap();
    let side = std::fs::read_to_string(o.outdir.join("main.mfw")).unwrap();
    let chart = "widget|fig-chart|chart|chart@1|||house||spec=charts/ablation.vl.json|height=142.26378pt|Ablation chart";
    assert!(side.contains(chart), "the fixture sidecar changed shape");
    std::fs::write(
        o.outdir.join("main.mfw"),
        side.replace(chart, HEAT_KEY_LINE),
    )
    .unwrap();
    std::fs::create_dir_all(root.join("data")).unwrap();
    std::fs::write(root.join("data/grid.csv"), GRID_KEY).unwrap();
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../embed-runtime/samples/heatmap@1");
    let to = root.join("runtimes/heatmap@1");
    std::fs::create_dir_all(&to).unwrap();
    for e in std::fs::read_dir(&from).unwrap().flatten() {
        let t = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            std::fs::create_dir_all(&t).unwrap();
            for f in std::fs::read_dir(e.path()).unwrap().flatten() {
                std::fs::copy(f.path(), t.join(f.file_name())).unwrap();
            }
        } else {
            std::fs::copy(e.path(), &t).unwrap();
        }
    }
    (cx, id, root)
}

fn custom_check(c: &(Core, String, PathBuf)) -> crate::widget_approval::RuntimeChecked {
    crate::widget_approval::Reader(&c.0)
        .check(
            &c.1,
            "heatmap@1",
            &crate::widget_approval::Users {
                widgets: vec!["fig-chart".into()],
                ..Default::default()
            },
        )
        .unwrap()
}

fn custom_allow(c: &(Core, String, PathBuf)) {
    let digest = custom_check(c).snapshot.digest;
    crate::widget_approval::Writer(&c.0)
        .decide(&crate::widget_approval::RuntimeDecisionParams {
            root_id: c.1.clone(),
            main_rel: "main.tex".into(),
            runtime: "heatmap@1".into(),
            digest,
            decision: crate::widget_approval::RuntimeDecision::Approved,
        })
        .unwrap();
}

fn custom_revoke(c: &(Core, String, PathBuf)) {
    let digest = custom_check(c).snapshot.digest;
    crate::widget_approval::Writer(&c.0)
        .decide(&crate::widget_approval::RuntimeDecisionParams {
            root_id: c.1.clone(),
            main_rel: "main.tex".into(),
            runtime: "heatmap@1".into(),
            digest,
            decision: crate::widget_approval::RuntimeDecision::Revoked,
        })
        .unwrap();
}

fn custom_widget(c: &(Core, String, PathBuf)) -> Widget {
    widgets(&c.0, &c.1, Utf8UnixPath::new("main.tex"))
        .unwrap()
        .widgets
        .into_iter()
        .find(|w| w.id == "fig-chart")
        .unwrap()
}

fn custom_key(c: &(Core, String, PathBuf), theme: &Theme) -> Option<(String, String)> {
    custom_key_now(
        &c.0,
        &c.1,
        Utf8UnixPath::new("main.tex"),
        &custom_widget(c),
        theme,
        &users_of(&c.0, &c.1),
    )
}

#[test]
fn a_custom_widget_is_keyed_only_while_its_runtime_is_approved() {
    let c = custom_setup("custom-keyed");
    let house = Theme::house();
    assert!(custom_key(&c, &house).is_none(), "unapproved, no key");
    custom_allow(&c);
    let (key, digest) = custom_key(&c, &house).expect("approved, keyed");
    assert!(is_key(&key));
    assert_eq!(digest, custom_check(&c).snapshot.digest);
    custom_revoke(&c);
    assert!(custom_key(&c, &house).is_none(), "revoked, no key");
}

#[test]
fn a_custom_widget_with_its_own_poster_has_no_key() {
    let c = custom_setup("custom-key-explicit");
    let o = crate::outputs::outputs_of(&c.0, &c.1, Utf8UnixPath::new("main.tex")).unwrap();
    let side = std::fs::read_to_string(o.outdir.join("main.mfw")).unwrap();
    std::fs::write(
        o.outdir.join("main.mfw"),
        side.replace("|||house||primary=", "|||house|figures/chart.png|primary="),
    )
    .unwrap();
    custom_allow(&c);
    assert!(
        custom_key(&c, &Theme::house()).is_none(),
        "an explicit poster= wins, so nothing is keyed"
    );
}

#[test]
fn a_custom_key_names_runtime_digest_ref_sources_options_theme_and_renderer() {
    let c = custom_setup("custom-keyvec");
    custom_allow(&c);
    let house = Theme::house();
    let (k0, d0) = custom_key(&c, &house).unwrap();
    // Stable for the same input.
    assert_eq!(custom_key(&c, &house).unwrap().0, k0);
    // The golden vector: runtime digest, ref, sources+options, theme and
    // renderer version, in that composition. A changed key orphans cached
    // posters, so update this only when the material intentionally changes.
    assert_eq!(
        k0, "f1887ad3eb914cf8280f16b0ea0fc558850d50c1c55c2788132b45ec954c9fbe",
        "the key composition changed"
    );
    // A new page colour renders a new poster.
    let cream = include_str!("../../../../testdata/theme/cream-times.mfw");
    let cream = crate::widgets::Paper::parse(cream, None).unwrap().theme;
    assert_ne!(custom_key(&c, &cream).unwrap().0, k0, "theme");
    // New bound options name a poster that does not exist yet (the runtime
    // is untouched, so this stays approved).
    let o = crate::outputs::outputs_of(&c.0, &c.1, Utf8UnixPath::new("main.tex")).unwrap();
    let side = std::fs::read_to_string(o.outdir.join("main.mfw")).unwrap();
    std::fs::write(
        o.outdir.join("main.mfw"),
        side.replace("scheme=div", "scheme=seq"),
    )
    .unwrap();
    assert_ne!(custom_key(&c, &house).unwrap().0, k0, "options");
    std::fs::write(
        o.outdir.join("main.mfw"),
        std::fs::read_to_string(o.outdir.join("main.mfw"))
            .unwrap()
            .replace("scheme=seq", "scheme=div"),
    )
    .unwrap();
    // New source bytes do too.
    std::fs::write(c.2.join("data/grid.csv"), "9,9\n").unwrap();
    assert_ne!(custom_key(&c, &house).unwrap().0, k0, "sources");
    std::fs::write(c.2.join("data/grid.csv"), GRID_KEY).unwrap();
    // A changed runtime digest names one as well, once approved again.
    std::fs::write(
        c.2.join("runtimes/heatmap@1/index.html"),
        std::fs::read_to_string(c.2.join("runtimes/heatmap@1/index.html")).unwrap() + "<!-- v2 -->",
    )
    .unwrap();
    assert!(
        custom_key(&c, &house).is_none(),
        "changed runtime lapses the approval"
    );
    custom_allow(&c);
    let (k1, d1) = custom_key(&c, &house).unwrap();
    assert_ne!(k1, k0, "runtime digest");
    assert_ne!(d1, d0);
    // The ref itself is key material.
    let snap = custom_check(&c).snapshot;
    let manifest = snap.manifest.clone().unwrap();
    let mut other = custom_widget(&c);
    other.runtime = Some("other@1".into());
    let kr = custom_material(
        &c.0,
        &c.1,
        Utf8UnixPath::new("main.tex"),
        &other,
        &house,
        &snap,
        &manifest,
    )
    .unwrap();
    assert_ne!(kr, k1, "ref");
}
