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
    let dir = crate::test_scratch::dir(&format!("widgets-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    let main_path = dir.join(main);
    std::fs::create_dir_all(main_path.parent().unwrap()).unwrap();
    std::fs::write(&main_path, "x").unwrap();
    let root = dunce::canonicalize(&dir).unwrap();
    let id = format!("widgets-{name}");
    crate::fs::grant_root(cx, &id, &root.to_string_lossy()).unwrap();
    let o = crate::outputs::outputs_of(cx, &id, Utf8UnixPath::new(main)).unwrap();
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
    assert_eq!(
        order,
        [
            "fig-mesh",
            "fig-clip",
            "tab-results",
            "fig-chart",
            "fig-demo"
        ]
    );
    let mesh = by_id(&l, "fig-mesh");
    assert_eq!(mesh.kind, WidgetType::parse("model").unwrap());
    assert_eq!(mesh.runtime.as_deref(), Some("model@1"));
    assert_eq!(
        (mesh.label.as_deref(), mesh.figure.as_deref()),
        (Some("fig:mesh"), Some("1"))
    );
    assert_eq!(
        mesh.sources,
        [WidgetSource {
            role: "model".into(),
            path: "models/mesh.glb".into()
        }]
    );
    assert_eq!(mesh.poster.as_deref(), Some("figures/mesh.png"));
    assert!(mesh.alt.starts_with("Avatar mesh"));
    assert_eq!(mesh.theme, "house");
    assert_eq!(
        (mesh.width, mesh.height, mesh.line_width),
        (170.71652, 170.71652, 345.0)
    );

    // A pre-caption widget records no label rather than a stale one.
    let clip = by_id(&l, "fig-clip");
    assert_eq!((clip.label.clone(), clip.figure.clone()), (None, None));
    // Widgets outside a captioned float record no label or figure either:
    // the previous float's caption must not leak into them.
    for id in ["tab-results", "fig-chart", "fig-demo"] {
        let w = by_id(&l, id);
        assert_eq!((w.label.clone(), w.figure.clone()), (None, None), "{id}");
    }
    // The empty remote= and sha256= entries are not listed.
    assert_eq!(
        clip.options
            .iter()
            .map(|o| o.key.as_str())
            .collect::<Vec<_>>(),
        ["height"]
    );

    let table = by_id(&l, "tab-results");
    assert_eq!(
        (table.kind, table.poster.clone()),
        (WidgetType::parse("table").unwrap(), None)
    );
    assert_eq!(
        table.options,
        [WidgetOption {
            key: "pdfrows".into(),
            value: "2".into()
        }]
    );

    let html = by_id(&l, "fig-demo");
    assert_eq!(
        (html.kind, html.runtime.as_deref()),
        (WidgetType::Custom, Some("html:widgets/demo"))
    );
    assert!(html.sources.is_empty());

    let json = serde_json::to_value(mesh).unwrap();
    assert_eq!(json["type"], "model");
    assert_eq!(json["width"], mesh.width);
    assert!(serde_json::to_value(clip).unwrap().get("label").is_none());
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
    for bad in crate::test_scratch::escapes() {
        assert!(widgets(cx, &id, Utf8UnixPath::new(bad)).is_err(), "{bad}");
    }
    let _ = std::fs::remove_dir_all(out);
}

#[test]
fn a_malformed_sidecar_fails_loudly() {
    let cx = &Core::default();
    let line = "widget|fig-mesh|model|model@1|fig:mesh|1|house|figures/mesh.png|model=models/mesh.glb|height=1pt|Alt";
    let cases: [(&str, String, &str); 7] = [
        (
            "hdr",
            format!("mfw 3\n{line}\n"),
            "unsupported widget sidecar",
        ),
        ("old", format!("mfw 1\n{line}\n"), OLD_PACKAGE),
        (
            "fields",
            "mfw 2\nwidget|a|model\n".to_string(),
            "3 fields, expected 11",
        ),
        ("kind", "mfw 2\nthing|a\n".to_string(), "unknown record"),
        ("dup", format!("mfw 2\n{line}\n{line}\n"), "duplicate id"),
        (
            "type",
            format!("mfw 2\n{}\n", line.replace("|model|", "|sphere|")),
            "unknown type `sphere`",
        ),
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

#[test]
fn options_with_a_format_are_canonical_in_the_list_and_bad_ones_fail() {
    let cx = &Core::default();
    let side = REAL_SIDECAR
        .replace(
            "height=170.71652pt|",
            "height=170.71652pt,camera=pos=0 0 5 target=0 0 0,size=640x480,background=FFF|",
        )
        .replace(
            "|spec=charts/ablation.vl.json|height=142.26378pt|",
            "|spec=charts/ablation.vl.json|height=142.26378pt,scale=1.50|",
        );
    let (id, root, out) = compiled(cx, "params", "main.tex", Some(&side));
    std::fs::create_dir_all(root.join("widgets/demo")).unwrap();
    std::fs::write(root.join("widgets/demo/index.html"), "<p>hi</p>").unwrap();
    let l = widgets(cx, &id, Utf8UnixPath::new("main.tex")).unwrap();
    let opt = |w: &str, k: &str| {
        by_id(&l, w)
            .options
            .iter()
            .find(|o| o.key == k)
            .map(|o| o.value.clone())
    };
    assert_eq!(
        opt("fig-mesh", "camera").as_deref(),
        Some("1 0 0 0 0 1 0 0 0 0 1 0 0 0 5 1")
    );
    assert_eq!(opt("fig-mesh", "size").as_deref(), Some("640x480"));
    assert_eq!(opt("fig-mesh", "background").as_deref(), Some("#ffffff"));
    assert_eq!(opt("fig-chart", "scale").as_deref(), Some("1.5"));
    let _ = std::fs::remove_dir_all(out);

    for (name, from, to, want) in [
        (
            "cam",
            "height=170.71652pt|",
            "height=170.71652pt,camera=1 2 3|",
            "widget fig-mesh: a camera matrix has 16 numbers",
        ),
        (
            "size",
            "height=170.71652pt|",
            "height=170.71652pt,size=big|",
            "widget fig-mesh: size= is WxH",
        ),
        (
            "scale",
            "height=170.71652pt|",
            "height=170.71652pt,scale=2|",
            "widget fig-mesh: runtime model@1 has no option `scale`",
        ),
    ] {
        let (id, _r, out) = compiled(
            cx,
            &format!("params-{name}"),
            "main.tex",
            Some(&REAL_SIDECAR.replace(from, to)),
        );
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
fn an_html_folder_is_named_from_the_project_root() {
    let main = |m: &str, f: &str| html_root_relative(Utf8UnixPath::new(m), f);
    assert_eq!(main("", "widgets/demo/"), "widgets/demo");
    assert_eq!(main("paper", "widgets/demo"), "paper/widgets/demo");
    assert_eq!(main("paper", "./w/../shared/x/"), "paper/shared/x");
    assert_eq!(main("paper", "../shared"), "shared");
    assert_eq!(main("", "../x"), "../x");
    assert_eq!(main("paper", ".."), ".");
}

/// The custom runtime line the package writes (lane B's fixture, verbatim).
const CUSTOM_LINE: &str = "widget|fig-part|custom|stl-viewer@1|||house|figures/runtime-poster.png|primary=models/mesh.glb,texture=figures/runtime-texture.png,labels=data/results.csv|height=170.71652pt,color=accent,autorotate=true,expr=a=b,ratio=0.5|Orbitable flange";

/// A paper of the one widget `line` records, with its size.
fn custom(line: &str) -> Result<Paper, String> {
    let id = line.split('|').nth(1).unwrap();
    Paper::parse(&format!("mfw 2\n{line}\n{}\n", size_line(id)))
}

#[test]
fn a_custom_record_reads_with_its_runtime_sources_and_options_verbatim() {
    let s = custom(CUSTOM_LINE).unwrap();
    let r = &s.widgets[0];
    assert_eq!(r.kind, WidgetType::Custom);
    assert_eq!(r.runtime.as_deref(), Some("stl-viewer@1"));
    assert_eq!(r.poster.as_deref(), Some("figures/runtime-poster.png"));
    let roles: Vec<(&str, &str)> = r
        .sources
        .iter()
        .map(|s| (s.role.as_str(), s.path.as_str()))
        .collect();
    assert_eq!(
        roles,
        [
            ("primary", "models/mesh.glb"),
            ("texture", "figures/runtime-texture.png"),
            ("labels", "data/results.csv")
        ]
    );
    let opts: Vec<(&str, &str)> = r
        .options
        .iter()
        .map(|o| (o.key.as_str(), o.value.as_str()))
        .collect();
    assert_eq!(
        opts,
        [
            ("height", "170.71652pt"),
            ("color", "accent"),
            ("autorotate", "true"),
            ("expr", "a=b"),
            ("ratio", "0.5")
        ]
    );
    // `key=` means "use the default": it is not listed.
    let s = custom(&CUSTOM_LINE.replace("color=accent", "color=")).unwrap();
    assert!(!s.widgets[0].options.iter().any(|o| o.key == "color"));
}

#[test]
fn a_lost_poster_is_kept_apart_from_the_poster() {
    let line = CUSTOM_LINE.replace("|figures/runtime-poster.png|", "||");
    assert!(custom(&line).unwrap().widgets[0].lost_poster.is_none());
    for (word, why) in [
        ("missing", PosterLoss::Missing),
        ("format", PosterLoss::Format),
    ] {
        let s = custom(&format!("{line}\nnoposter|fig-part|{word}|a|b.webp")).unwrap();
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
        let e = custom(&format!("{line}\n{bad}")).unwrap_err();
        assert!(e.contains(says), "{bad}: {e}");
    }
}

#[test]
fn a_bad_custom_record_fails_the_list_with_its_message() {
    let cases = [
        (
            CUSTOM_LINE.replace("|stl-viewer@1|", "||"),
            "widget fig-part: a custom widget records no runtime",
        ),
        (
            CUSTOM_LINE.replace("|stl-viewer@1|", "|stl-viewer|"),
            "widget fig-part: runtime `stl-viewer` is not <name>@<major> (or names a reserved runtime)",
        ),
        // model@1 is the built-in itself; another major is a reserved name.
        (
            CUSTOM_LINE.replace("|stl-viewer@1|", "|model@2|"),
            "runtime `model@2` is not <name>@<major>",
        ),
        (
            CUSTOM_LINE.replace("|stl-viewer@1|", "|stl-viewer@0|"),
            "runtime `stl-viewer@0` is not",
        ),
        (
            CUSTOM_LINE.replace("texture=", "primary="),
            "widget fig-part: source role `primary` is given twice",
        ),
        (
            CUSTOM_LINE.replace("labels=", "Labels="),
            "widget fig-part: source role `Labels` is not a plain word",
        ),
        (
            CUSTOM_LINE.replace("color=", "col-or="),
            "widget fig-part: option key `col-or` is not a plain word",
        ),
        // A vocabulary key is checked by its format for custom runtimes too.
        (
            CUSTOM_LINE.replace("color=accent", "camera=0 0 1"),
            "a camera matrix has 16 numbers",
        ),
    ];
    for (line, want) in cases {
        let e = custom(&line).unwrap_err();
        assert!(e.contains(want), "want `{want}` in: {e}");
    }
}

#[test]
fn a_built_in_without_a_hook_is_that_built_in_with_its_primary_role() {
    let line = "widget|fig-c|custom|chart@1|||house||primary=charts/a.vl.json,data=data/a.csv,data=data/b.csv|height=10pt,scale=2|A chart";
    let r = &custom(line).unwrap().widgets[0];
    assert_eq!(r.kind, WidgetType::parse("chart").unwrap());
    let roles: Vec<_> = r.sources.iter().map(|s| s.role.as_str()).collect();
    assert_eq!(roles, ["spec", "data", "data"]);
    // A custom runtime still may not repeat primary, and other repeats are
    // the runtime's to allow (bind checks them).
    let twice = CUSTOM_LINE.replace("labels=", "texture=");
    assert!(custom(&twice).is_ok());
    // An empty main argument records no primary: a runtime with no sources
    // (bind checks that the runtime takes none).
    let none = custom(&CUSTOM_LINE.replace("primary=models/mesh.glb,", "")).unwrap();
    assert!(
        none.widgets[0]
            .sources
            .iter()
            .all(|s| s.role != crate::runtimes::PRIMARY)
    );
}

#[test]
fn a_custom_widget_joins_its_placeholder_and_lists_without_its_runtime() {
    // The binding's placeholder for \interactiveruntime.
    let html = "<p><span class=\"ltx_text m-widget m-widget-custom\"></span></p>";
    let side = custom(CUSTOM_LINE).unwrap().widgets;
    let j = crate::reflow::join::join(html, &side).unwrap();
    assert_eq!(j[0].placeholder.kind, WidgetType::Custom);
    assert_eq!(j[0].id, "fig-part");
    let html_kind = "<p><span class=\"ltx_text m-widget m-widget-model\"></span></p>";
    assert!(crate::reflow::join::join(html_kind, &side).is_err());

    // In the fixture's place of fig-chart: listed, no runtime read
    // (the project has no runtimes/ folder at all).
    let line = CUSTOM_LINE.replace("fig-part", "fig-chart");
    let sidecar = REAL_SIDECAR.replace(
        "widget|fig-chart|chart|chart@1|||house|figures/chart.png|spec=charts/ablation.vl.json|height=142.26378pt|Ablation chart",
        &line,
    );
    assert_ne!(sidecar, REAL_SIDECAR);
    let cx = &Core::default();
    let (id, root, out) = compiled(cx, "custom", "main.tex", Some(&sidecar));
    std::fs::create_dir_all(root.join("widgets/demo")).unwrap();
    std::fs::write(root.join("widgets/demo/index.html"), "<p>hi</p>").unwrap();
    let l = widgets(cx, &id, Utf8UnixPath::new("main.tex")).unwrap();
    let w = by_id(&l, "fig-chart");
    assert_eq!(
        (w.kind, w.runtime.as_deref()),
        (WidgetType::Custom, Some("stl-viewer@1"))
    );
    assert!(!root.join("runtimes").exists());
    assert_eq!(serde_json::to_value(w).unwrap()["type"], "custom");
    let _ = std::fs::remove_dir_all(out);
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
    let s = custom(&format!("{CUSTOM_LINE}\nfloat|fig-part|fig:part|3")).unwrap();
    assert_eq!(s.widgets[0].label.as_deref(), Some("fig:part"));
    assert_eq!(s.widgets[0].figure.as_deref(), Some("3"));
    // One the widget line did record stays.
    let labelled = CUSTOM_LINE.replace("|stl-viewer@1|||", "|stl-viewer@1|fig:own|2|");
    let s = custom(&format!("{labelled}\nfloat|fig-part|fig:part|3")).unwrap();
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
        let e = custom(&format!("{CUSTOM_LINE}\n{bad}")).unwrap_err();
        assert!(e.contains(says), "{bad}: {e}");
    }
}

/// `size|<id>|<width>|<height>|<line width>` gives the typeset box and the
/// line it sits in; it must follow that widget's line and be three lengths
/// in points.
#[test]
fn a_size_record_names_its_widget_and_three_lengths() {
    let w = |record: &str| {
        Paper::parse(&format!("mfw 2\n{CUSTOM_LINE}\n{record}\n")).map(|p| p.widgets[0].clone())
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

/// `plate|<id>|#RRGGBB` gives the named widget its own plate; it must follow
/// that widget's line and be a colour.
#[test]
fn a_plate_record_names_its_widget_and_a_colour() {
    let s = custom(&format!("{CUSTOM_LINE}\nplate|fig-part|#faf3e8")).unwrap();
    assert_eq!(s.widgets[0].plate.as_deref(), Some("#FAF3E8"));
    assert!(custom(CUSTOM_LINE).unwrap().widgets[0].plate.is_none());
    for (bad, says) in [
        ("plate|fig-other|#FFFFFF", "unknown widget"),
        ("plate|fig-part|FFFFFF", "not #RRGGBB"),
        ("plate|fig-part|#FFF", "not #RRGGBB"),
        ("plate|fig-part", "names a widget and a colour"),
    ] {
        let e = custom(&format!("{CUSTOM_LINE}\n{bad}")).unwrap_err();
        assert!(e.contains(says), "{bad}: {e}");
    }
    let e = custom(&format!("plate|fig-part|#FFFFFF\n{CUSTOM_LINE}")).unwrap_err();
    assert!(
        e.contains("unknown widget"),
        "a plate before its widget: {e}"
    );
}
