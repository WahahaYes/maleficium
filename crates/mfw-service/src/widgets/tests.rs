use super::*;
use std::path::PathBuf;

/// What the package records for a paper like e2e/fixtures/interactive.
const REAL_SIDECAR: &str = include_str!("../../testdata/interactive/main.mfw");

/// A project with `main` (relative, e.g. `main.tex` or `paper/main.tex`)
/// and its outdir holding a pdf and the given sidecar. Returns the root id,
/// the project root and the outdir (to clean up).
fn compiled(
    cx: &Core,
    name: &str,
    main: &str,
    sidecar: Option<&str>,
) -> (String, PathBuf, PathBuf) {
    let dir = mfw_project::test_scratch::dir(&format!("widgets-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    let main_path = dir.join(main);
    std::fs::create_dir_all(main_path.parent().unwrap()).unwrap();
    std::fs::write(&main_path, "x").unwrap();
    let root = dunce::canonicalize(&dir).unwrap();
    let id = format!("widgets-{name}");
    cx.roots().grant_root(&id, &root.to_string_lossy()).unwrap();
    let o = mfw_project::outputs::outputs_of(&cx.project(&id).unwrap(), Utf8UnixPath::new(main))
        .unwrap();
    let _ = std::fs::remove_dir_all(&o.outdir);
    std::fs::create_dir_all(&o.outdir).unwrap();
    let stem = o.main_file.strip_suffix(".tex").unwrap();
    std::fs::write(o.outdir.join(&o.pdf_name), "%PDF-1.5").unwrap();
    if let Some(side) = sidecar {
        std::fs::write(o.outdir.join(format!("{stem}.mfw")), side).unwrap();
    }
    (id, root, o.outdir)
}

fn by_id<'a>(l: &'a WidgetList, id: &str) -> &'a Widget {
    l.widgets.iter().find(|w| w.id == id).unwrap()
}

#[test]
fn the_fixture_joins_into_a_typed_list_in_document_order() {
    let cx = &Core::default();
    let (id, root, out) = compiled(cx, "full", "main.tex", Some(REAL_SIDECAR));
    let bundle = root.join("widgets/demo");
    std::fs::create_dir_all(&bundle).unwrap();
    std::fs::write(bundle.join("index.html"), "<p>hi</p>").unwrap();

    let l = widgets(cx, &id, Utf8UnixPath::new("main.tex")).unwrap();
    let order: Vec<&str> = l.widgets.iter().map(|w| w.id.as_str()).collect();
    assert_eq!(order, ["fig-above", "fig-below", "fig-no-alt", "fig-demo"]);
    let above = by_id(&l, "fig-above");
    assert_eq!(above.folder, "widgets/shared sheet");
    assert_eq!(
        (above.label.as_deref(), above.figure.as_deref()),
        (Some("fig:above"), Some("1"))
    );
    assert_eq!(above.poster.as_deref(), Some("figures/demo.png"));
    assert_eq!(above.alt, "A sheet under its caption");
    assert_eq!(
        (above.width, above.height, above.line_width),
        (228.02924, 227.62204, 345.0)
    );
    let options: Vec<(&str, &str)> = above
        .options
        .iter()
        .map(|o| (o.key.as_str(), o.value.as_str()))
        .collect();
    assert_eq!(
        options,
        [("height", "227.62204pt"), ("options", "label=above")]
    );

    // A widget before its caption gets its own float's label, never the
    // previous one's; one outside a captioned float gets none.
    let below = by_id(&l, "fig-below");
    assert_eq!(
        (below.label.as_deref(), below.figure.as_deref()),
        (Some("fig:below"), Some("2"))
    );
    for id in ["fig-no-alt", "fig-demo"] {
        let w = by_id(&l, id);
        assert_eq!((w.label.clone(), w.figure.clone()), (None, None), "{id}");
    }
    assert_eq!(by_id(&l, "fig-no-alt").alt, "");
    assert_eq!(by_id(&l, "fig-demo").poster, None);

    let _ = std::fs::remove_dir_all(out);
}

#[test]
fn a_compile_without_a_sidecar_lists_nothing() {
    let cx = &Core::default();
    let (id, _r, out) = compiled(cx, "plain", "main.tex", None);
    assert_eq!(
        widgets(cx, &id, Utf8UnixPath::new("main.tex"))
            .unwrap()
            .widgets,
        []
    );
    let _ = std::fs::remove_dir_all(out);
}

#[test]
fn a_main_that_never_compiled_is_an_error() {
    let cx = &Core::default();
    let (id, _r, out) = compiled(cx, "none", "main.tex", Some(REAL_SIDECAR));
    std::fs::remove_file(out.join("main.pdf")).unwrap();
    let e = widgets(cx, &id, Utf8UnixPath::new("main.tex")).unwrap_err();
    assert!(e.contains("no compiled pdf"), "{e}");
    let _ = std::fs::remove_dir_all(out);

    assert!(widgets(cx, "nope", Utf8UnixPath::new("main.tex")).is_err());
    let (id, _r, out) = compiled(cx, "esc", "main.tex", None);
    for bad in mfw_project::test_scratch::escapes() {
        assert!(widgets(cx, &id, Utf8UnixPath::new(bad)).is_err(), "{bad}");
    }
    let _ = std::fs::remove_dir_all(out);
}

#[test]
fn a_malformed_sidecar_fails_loudly() {
    let cx = &Core::default();
    let line = "widget|fig-part|widgets/part|fig:part|1|figures/part.png|height=1pt|Alt";
    let cases: [(&str, String, &str); 6] = [
        (
            "hdr",
            format!("mfw 3\n{line}\n"),
            "unsupported widget sidecar",
        ),
        ("old", format!("mfw 1\n{line}\n"), OLD_PACKAGE),
        (
            "fields",
            "mfw 2\nwidget|a|widgets/a\n".to_string(),
            "3 fields, expected 8",
        ),
        ("kind", "mfw 2\nthing|a\n".to_string(), "unknown record"),
        ("dup", format!("mfw 2\n{line}\n{line}\n"), "duplicate id"),
        (
            "pair",
            format!("mfw 2\n{}\n", line.replace("height=1pt", "height")),
            "malformed option",
        ),
    ];
    for (name, side, want) in cases {
        let (id, _r, out) = compiled(cx, &format!("bad-{name}"), "main.tex", Some(&side));
        let e = widgets(cx, &id, Utf8UnixPath::new("main.tex")).unwrap_err();
        assert!(e.contains(want), "{name}: {e}");
        let _ = std::fs::remove_dir_all(out);
    }
}

/// The size record that follows widget `id`'s line.
fn size_line(id: &str) -> String {
    format!("size|{id}|100.0pt|50.0pt|345.0pt")
}

#[test]
fn a_widgets_folder_is_named_from_the_project_root() {
    assert_eq!(joined("", "widgets/demo/"), "widgets/demo");
    assert_eq!(joined("paper", "widgets/demo"), "paper/widgets/demo");
    assert_eq!(joined("paper", "./w/../shared/x/"), "paper/shared/x");
    assert_eq!(joined("paper", "../shared"), "shared");
    assert_eq!(joined("paper", "../../../x/../y"), "../../y");
    assert_eq!(joined("paper", "/shared/../../x/"), "/x");
    assert_eq!(joined("paper", ".."), ".");
}

/// A widget line as the package writes it.
const LINE: &str = "widget|fig-part|widgets/part/|||figures/part.png|height=170.71652pt,options=expr=a%3Db&ratio=0.5|Orbitable flange";

/// A paper of the one widget `line` records, with its size.
fn paper(line: &str) -> Result<Paper, String> {
    let id = line.split('|').nth(1).unwrap();
    Paper::parse(&format!("mfw 2\n{line}\n{}\n", size_line(id)))
}

#[test]
fn a_record_reads_its_folder_and_options_verbatim() {
    let options = |line: &str| {
        let w = &paper(line).unwrap().widgets[0];
        assert_eq!(w.folder, "widgets/part/");
        assert_eq!(w.poster.as_deref(), Some("figures/part.png"));
        w.options
            .iter()
            .map(|o| format!("{}: {}", o.key, o.value))
            .collect::<Vec<_>>()
    };
    let fragment = "options: expr=a%3Db&ratio=0.5";
    assert_eq!(options(LINE), ["height: 170.71652pt", fragment]);
    // `key=` is an option left out.
    assert_eq!(
        options(&LINE.replace("height=170.71652pt", "height=")),
        [fragment]
    );
}

#[test]
fn a_lost_poster_is_kept_apart_from_the_poster() {
    let line = LINE.replace("|figures/part.png|", "||");
    assert!(paper(&line).unwrap().widgets[0].lost_poster.is_none());
    for (word, why) in [
        ("missing", PosterLoss::Missing),
        ("format", PosterLoss::Format),
    ] {
        let s = paper(&format!("{line}\nnoposter|fig-part|{word}|a|b.webp")).unwrap();
        assert!(s.widgets[0].poster.is_none());
        assert_eq!(
            s.widgets[0].lost_poster,
            Some(LostPoster {
                path: "a|b.webp".into(),
                why
            })
        );
    }
    for (bad, says) in [
        ("noposter|fig-other|missing|a.png", "unknown widget"),
        ("noposter|fig-part|lost|a.png", "`lost` is no reason"),
        ("noposter|fig-part|missing", "a reason and a path"),
    ] {
        let e = paper(&format!("{line}\n{bad}")).unwrap_err();
        assert!(e.contains(says), "{bad}: {e}");
    }
}

/// `style|<path>` names the author's reader stylesheet: carried on the
/// theme (house when the sidecar has no theme lines), one file per record.
#[test]
fn a_style_record_rides_on_the_theme() {
    let s = Paper::parse("mfw 2\nstyle|reader.css\n").unwrap();
    let t = s.theme;
    assert_eq!(t.style.as_deref(), Some("reader.css"));
    assert_eq!(
        t.css().unwrap(),
        crate::theme::Theme::house().css().unwrap()
    );
    assert_eq!(
        Paper::parse("mfw 2\n").unwrap().theme,
        crate::theme::Theme::house()
    );
    for bad in ["style|", "style|a.css|b.css", "style| "] {
        let e = Paper::parse(&format!("mfw 2\n{bad}\n")).unwrap_err();
        assert!(e.contains("names one file"), "{bad}: {e}");
    }
}

/// `float|<id>|<label>|<figure>` gives a widget placed before its float's
/// \caption\label the label and number it recorded empty; never overrides.
#[test]
fn a_float_record_fills_a_label_and_figure_recorded_empty() {
    // The fixture's widget line records no label and no figure.
    let s = paper(&format!("{LINE}\nfloat|fig-part|fig:part|3")).unwrap();
    assert_eq!(s.widgets[0].label.as_deref(), Some("fig:part"));
    assert_eq!(s.widgets[0].figure.as_deref(), Some("3"));
    // One the widget line did record stays.
    let labelled = LINE.replace("|widgets/part/|||", "|widgets/part/|fig:own|2|");
    let s = paper(&format!("{labelled}\nfloat|fig-part|fig:part|3")).unwrap();
    assert_eq!(s.widgets[0].label.as_deref(), Some("fig:own"));
    assert_eq!(s.widgets[0].figure.as_deref(), Some("2"));
    for (bad, says) in [
        ("float|fig-other|fig:x|1", "unknown widget"),
        (
            "float|fig-part|fig:x",
            "names a widget, a label and a figure",
        ),
        (
            "float|fig-part|fig:x|1|2",
            "names a widget, a label and a figure",
        ),
    ] {
        let e = paper(&format!("{LINE}\n{bad}")).unwrap_err();
        assert!(e.contains(says), "{bad}: {e}");
    }
}

/// `size|<id>|<width>|<height>|<line width>` gives the typeset box and the
/// line it sits in; it must follow that widget's line and be three lengths
/// in points.
#[test]
fn a_size_record_names_its_widget_and_three_lengths() {
    let w = |record: &str| {
        Paper::parse(&format!("mfw 2\n{LINE}\n{record}\n")).map(|p| p.widgets[0].clone())
    };
    let s = w("size|fig-part|241.14749pt|0.0pt|345.0pt").unwrap();
    assert_eq!((s.width, s.height, s.line_width), (241.14749, 0.0, 345.0));
    for (bad, says) in [
        ("", "widget fig-part: no size in the sidecar"),
        ("size|fig-other|1pt|2pt|3pt", "unknown widget"),
        ("size|fig-part|1pt|2|3pt", "three lengths in pt"),
        ("size|fig-part|1pt|-2pt|3pt", "three lengths in pt"),
        ("size|fig-part|1pt|2pt|0pt", "three lengths in pt"),
        ("size|fig-part|1pt|2pt", "three lengths in pt"),
        ("size|fig-part|1pt|2pt|3pt|x", "three lengths in pt"),
    ] {
        let e = w(bad).unwrap_err();
        assert!(e.contains(says), "{bad}: {e}");
    }
}
