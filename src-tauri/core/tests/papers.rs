//! The fixture papers of `e2e/fixtures/interactive/` through the real engine:
//! every paper compiles or fails naming its cause, the sidecar and the widget
//! list read as the papers say, the live-equation vectors agree with l3fp, and
//! the exportable papers export in both profiles into `target/papers-bundles/`
//! with each converted widget placeholder joined to its record.
//! `make test-papers` runs it with `MFW_ENGINE` set.

use maleficium_core::bundle::{self, BundleProfile, BundleWarningKind};
use maleficium_core::widgets::{self, WidgetList, WidgetRect};
use maleficium_core::{Core, CoreConfig, EngineCfg, MainOutputs, compile, os_dirs, outputs_of};
use maleficium_events::{CompileLine, CompileReport};

use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{Array, Dict, Rect, String as PdfString};
use std::collections::{BTreeMap, HashMap};
use std::fmt::Debug;
use std::path::{Path, PathBuf};
use typed_path::Utf8UnixPath;

const ROOT_ID: &str = "ip";

/// The papers that fail, each with words of the message that names why:
/// `<paper>: <words>`, one per line.
const FAILS: &str = r"bad-duplicate.tex: Duplicate widget id
bad-id.tex: must match [a-z0-9]
bad-missing.tex: not found
bad-noalt.tex: alt= is required
bad-builtin-option.tex: table widgets take no option `zoom'
bad-builtin-comma.tex: character `,' is not allowed in columns
bad-origins.tex: framedomains= `http://a.example.org' is malformed
bad-origins-type.tex: framedomains= does not apply to video widgets
bad-size.tex: size= `large' is malformed
bad-runtime-missing.tex: \interactiveruntime needs runtime=<name>@<major>
bad-runtime-ref.tex: runtime= `Stl_Viewer' must be <name>@<major>: a lowercase letter, 1 to 39 letters, digits or dashes, then @ and a major version 1 to 9999
bad-runtime-reserved.tex: runtime name `html' is reserved
bad-runtime-reserved-prefix.tex: runtime name `maleficium-x' is reserved
bad-runtime-noalt.tex: alt= is required
bad-runtime-missing-file.tex: File `figures/no-such.png' not found
bad-runtime-source.tex: sources= entry `figures/runtime-texture.png' must be role=path
bad-runtime-role.tex: source role `Tex' must be a lowercase letter then up to 15 letters or digits, and not primary
bad-runtime-role-primary.tex: source role `primary' must be a lowercase letter then up to 15 letters or digits, and not primary
bad-runtime-source-missing.tex: File `figures/no-such.png' not found
bad-runtime-novalue.tex: option `autorotate' needs a value: write autorotate=...
bad-runtime-reserved-key.tex: option key `inline' is an argument of \interactiveruntime, not a runtime option
bad-runtime-key.tex: option key `Color' must be a lowercase letter then up to 23 letters or digits
bad-runtime-comma.tex: character `,' is not allowed in color
bad-runtime-comma-path.tex: character `,' is not allowed in tex
bad-runtime-bar.tex: character `|' is not allowed
bad-liveeq-implicit.tex: implicit multiplication is not allowed in `2k'
bad-liveeq-name.tex: unknown name 'q' in `q+1'
bad-liveeq-range.tex: default 3 is outside [0,2]
bad-liveeq-noparam.tex: declares or uses no param
bad-liveeq-outside.tex: \liveresult is only allowed inside liveequation
bad-liveeq-undefined.tex: is undefined at the defaults: `ln(k)'
bad-contents.tex: Contents flag `sideways' must be left, margin, top, inline or off
bad-pdfnote.tex: Reader pdf note flag `sideways' must be on or off
bad-measure.tex: Measure flag `huge' must be narrow, default, wide or full";

fn fails() -> impl Iterator<Item = (&'static str, &'static str)> {
    FAILS.lines().map(|l| l.split_once(": ").unwrap())
}

/// The papers that compile and export in both profiles.
const EXPORTS: &[&str] = &[
    "main.tex",
    "liveeq.tex",
    "plain.tex",
    "runtime.tex",
    "runtime-noposter.tex",
    "builtin-options.tex",
    "reader-flags.tex",
];

/// The papers that compile but whose widget list refuses an option, with
/// the widget and words of the refusal.
const REFUSED: &[(&str, &str, &str)] = &[
    (
        "builtin-option-type.tex",
        "fig-yes",
        "option loop=`yes` is not a boolean",
    ),
    ("bad-option.tex", "", "runtime model@1 has no option `zoom`"),
    ("bad-param.tex", "", "camera"),
];

const MAIN_IDS: [&str; 6] = [
    "fig-mesh",
    "fig-clip",
    "tab-results",
    "fig-chart",
    "fig-plotly",
    "fig-demo",
];
const UNFLOATED: [&str; 4] = ["tab-results", "fig-chart", "fig-plotly", "fig-demo"];

/// Every check by name, printed as it runs; the test fails at the end with
/// the names that failed, so one run reports them all.
#[derive(Default)]
struct Checks(Vec<String>);

impl Checks {
    fn check(&mut self, name: &str, ok: bool, detail: impl Debug) {
        if ok {
            println!("ok: {name}");
        } else {
            println!("FAIL: {name} ({detail:?})");
            self.0.push(name.to_string());
        }
    }
}

/// A scratch copy of a project granted on one core.
struct Paper {
    cx: Core,
    id: &'static str,
    root: PathBuf,
}

/// One finished compile: its report and every line it printed.
struct Compiled {
    report: CompileReport,
    text: String,
}

impl Compiled {
    fn ok(&self) -> bool {
        self.report.failure.is_none() && self.report.pdf_url.is_some()
    }
}

impl Paper {
    fn compile(&self, rel: &str) -> Compiled {
        let mut text = String::new();
        let mut sink = |l: &CompileLine| {
            text.push_str(&l.text);
            text.push('\n');
        };
        let report = compile::run_blocking(&self.cx, self.id, rel_path(rel), &mut sink)
            .unwrap_or_else(|e| panic!("{rel}: compile did not run: {e}"));
        text.push_str(&report.message);
        Compiled { report, text }
    }

    fn list(&self, rel: &str) -> Result<WidgetList, String> {
        widgets::listed(&self.cx, self.id, rel_path(rel))
    }

    fn outputs(&self, rel: &str) -> MainOutputs {
        outputs_of(&self.cx, self.id, rel_path(rel)).unwrap()
    }

    fn sidecar_path(&self, rel: &str) -> PathBuf {
        let o = self.outputs(rel);
        o.outdir.join(o.pdf_name.replace(".pdf", ".mfw"))
    }

    fn sidecar(&self, rel: &str) -> String {
        std::fs::read_to_string(self.sidecar_path(rel)).unwrap_or_default()
    }

    fn tex_log(&self, rel: &str) -> String {
        maleficium_core::tex_log(&self.cx, self.id, rel_path(rel)).unwrap_or_default()
    }

    fn pdf(&self, rel: &str) -> PathBuf {
        let o = self.outputs(rel);
        o.outdir.join(o.pdf_name)
    }
}

fn rel_path(rel: &str) -> &Utf8UnixPath {
    Utf8UnixPath::new(rel)
}

fn repo() -> PathBuf {
    dunce::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")).unwrap()
}

fn sty() -> PathBuf {
    repo().join("embed-runtime/tex/maleficium-interactive.sty")
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &to.join(e.file_name()));
        } else {
            std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
        }
    }
}

/// Every file under `dir` with its bytes.
fn tree(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            out.extend(tree(&p));
        } else {
            out.insert(p.clone(), std::fs::read(&p).unwrap());
        }
    }
    out
}

/// The `mfw:` annotations of a pdf with their rects, and whether any
/// annotation is a uri link.
fn annotations(pdf: &Path) -> (Vec<(String, Rect)>, bool) {
    let pdf = Pdf::new(std::fs::read(pdf).unwrap()).unwrap();
    let mut named = Vec::new();
    let mut links = false;
    for page in pdf.pages().iter() {
        let Some(annots) = page.raw().get::<Array>("Annots") else {
            continue;
        };
        for a in annots.iter::<Dict>() {
            links |= a.get::<Dict>("A").is_some_and(|d| d.contains_key("URI"));
            let name = a.get::<PdfString>("NM");
            if let Some(id) = name
                .as_ref()
                .and_then(|n| n.as_bytes().strip_prefix(b"mfw:"))
            {
                named.push((
                    String::from_utf8_lossy(id).into_owned(),
                    a.get::<Rect>("Rect").unwrap(),
                ));
            }
        }
    }
    (named, links)
}

fn same_rect(r: &Rect, w: &WidgetRect) -> bool {
    [(r.x0, w.x0), (r.y0, w.y0), (r.x1, w.x1), (r.y1, w.y1)]
        .iter()
        .all(|(a, b)| (a - b).abs() < 0.01)
}

/// The type the widget list gives a sidecar widget line: a built-in with no
/// package hook is recorded custom and listed as itself.
fn listed_type<'a>(w: &[&'a str]) -> &'a str {
    let name = w[3].split('@').next().unwrap_or("");
    if w[2] == "custom" && maleficium_core::builtins::by_name(name).is_some() {
        name
    } else {
        w[2]
    }
}

/// The lines of a sidecar whose first field is one of `kinds`.
fn lines_of<'a>(sidecar: &'a str, kinds: &[&str]) -> Vec<&'a str> {
    sidecar
        .lines()
        .filter(|l| kinds.contains(&l.split('|').next().unwrap_or("")))
        .collect()
}

#[test]
#[ignore = "needs the engine: make test-papers"]
fn fixture_papers() {
    assert!(
        std::env::var_os("MFW_ENGINE").is_some(),
        "set MFW_ENGINE to the engine (make test-papers does)"
    );
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let scratch = tmp.join("papers");
    let bundles = tmp.parent().unwrap().join("papers-bundles");
    for d in [&scratch, &bundles] {
        if d.exists() {
            std::fs::remove_dir_all(d).unwrap();
        }
    }
    let cx = Core::new(CoreConfig {
        dirs: os_dirs(Some(&scratch.join("data"))),
        engine: EngineCfg::from_env(),
    });
    let mut c = Checks::default();
    interactive(&mut c, &cx, &scratch.join("proj"), &bundles);
    vectors(&mut c, &cx, &scratch.join("vectors"));
    assert!(c.0.is_empty(), "{} checks failed: {:?}", c.0.len(), c.0);
}

/// interactive-run.sh's assertions, then the exports.
fn interactive(c: &mut Checks, cx: &Core, root: &Path, bundles: &Path) {
    let fixture = repo().join("e2e/fixtures/interactive");
    copy_dir(&fixture, root);
    // A project holds its own package: copy the canonical file in, as a template does.
    std::fs::copy(sty(), root.join("maleficium-interactive.sty")).unwrap();
    let root = dunce::canonicalize(root).unwrap();
    let granted = maleficium_core::grant_root(cx, ROOT_ID, &root.to_string_lossy());
    c.check(
        "grant project root",
        granted.as_ref() == Ok(&root),
        &granted,
    );
    c.check(
        "the project holds the package, identical to the canonical source",
        std::fs::read(root.join("maleficium-interactive.sty")).unwrap()
            == std::fs::read(sty()).unwrap(),
        "",
    );
    let before = tree(&root);
    let p = Paper {
        cx: cx.clone(),
        id: ROOT_ID,
        root,
    };

    let mut papers: Vec<String> = std::fs::read_dir(&fixture)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".tex"))
        .collect();
    papers.sort();
    let mut expected: Vec<&str> = fails()
        .map(|f| f.0)
        .chain(EXPORTS.iter().copied())
        .chain(["posters.tex"])
        .chain(REFUSED.iter().map(|r| r.0))
        .collect();
    expected.sort();
    c.check(
        "every fixture paper has an expectation",
        papers == expected,
        &papers,
    );

    // Nothing compiled yet: the widget list says so.
    let wn = p.list("bad-id.tex");
    c.check(
        "widget list before any compile is an error",
        wn.as_ref().is_err_and(|e| e.contains("compile it first")),
        &wn,
    );
    let wu = widgets::listed(cx, "nope", rel_path("main.tex"));
    c.check("widget list refuses unknown roots", wu.is_err(), &wu);

    let compiled: HashMap<&str, Compiled> =
        expected.iter().map(|rel| (*rel, p.compile(rel))).collect();

    for (rel, want) in fails() {
        let r = &compiled[rel];
        c.check(
            &format!("{rel} fails"),
            r.report.failure.is_some(),
            &r.report,
        );
        c.check(
            &format!("{rel} names the cause"),
            r.text.contains(want),
            &r.text,
        );
        c.check(
            &format!("{rel} writes no pdf"),
            r.report.pdf_url.is_none(),
            &r.report.pdf_url,
        );
    }

    main_paper(c, &p, &compiled["main.tex"]);
    liveeq_paper(c, &p, &compiled["liveeq.tex"]);

    c.check(
        "package-free document compiles",
        compiled["plain.tex"].ok(),
        &compiled["plain.tex"].report,
    );
    let wp = p.list("plain.tex");
    c.check(
        "package-free document lists no widgets",
        wp.as_ref().is_ok_and(|l| l.widgets.is_empty()),
        &wp,
    );

    // A custom runtime widget compiles with no runtimes/ folder in the project
    // and writes exactly one sidecar line: type custom, the main argument
    // under the reserved role primary, option values verbatim.
    c.check(
        "custom runtime document compiles with no runtimes/ folder",
        compiled["runtime.tex"].ok() && !p.root.join("runtimes").exists(),
        &compiled["runtime.tex"].report,
    );
    let rs = p.sidecar("runtime.tex");
    c.check(
        "custom runtime sidecar line is exact",
        lines_of(&rs, &["widget"])
            == ["widget|fig-part|custom|stl-viewer@1|||house|figures/runtime-poster.png\
                 |primary=models/mesh.glb,texture=figures/runtime-texture.png,labels=data/results.csv\
                 |height=170.71652pt,color=accent,autorotate=true,expr=a=b,ratio=0.5|Orbitable flange"],
        &rs,
    );
    // poster= is optional for a custom runtime: an empty poster field.
    c.check(
        "custom runtime without poster= compiles",
        compiled["runtime-noposter.tex"].ok(),
        &compiled["runtime-noposter.tex"].report,
    );
    let ns = p.sidecar("runtime-noposter.tex");
    c.check(
        "custom runtime without poster= records an empty poster field",
        lines_of(&ns, &["widget"])
            == [
                "widget|fig-noposter|custom|stl-viewer@1|||house||primary=models/mesh.glb\
                 |height=170.71652pt|Orbitable flange",
            ],
        &ns,
    );

    // A built-in macro passes its runtime.json options through as written;
    // the widget list keeps them, and refuses a value of the wrong type.
    c.check(
        "built-in runtime options compile",
        compiled["builtin-options.tex"].ok(),
        &compiled["builtin-options.tex"].report,
    );
    let bw = p.list("builtin-options.tex");
    let opts = |id: &str| -> BTreeMap<String, String> {
        bw.iter()
            .flat_map(|l| &l.widgets)
            .filter(|w| w.id == id)
            .flat_map(|w| &w.options)
            .map(|o| (o.key.clone(), o.value.clone()))
            .collect()
    };
    let lp = opts("fig-loop");
    c.check(
        "video options ride to the widget list",
        lp.get("loop").map(String::as_str) == Some("true")
            && lp.get("muted").map(String::as_str) == Some("true"),
        &bw,
    );
    let ts = opts("tab-sorted");
    let want: BTreeMap<String, String> = [
        ("pdfrows", "2"),
        ("sort", "score desc"),
        ("columns", "name;score"),
        ("format", "score=fixed:1"),
        ("maxrows", "3"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    c.check(
        "table options ride to the widget list as written",
        want.iter().all(|(k, v)| ts.get(k) == Some(v)),
        &ts,
    );
    // A hookless built-in takes any key the package lets through; its
    // runtime refuses what it does not declare when the widget is listed.
    for (rel, id, want) in REFUSED {
        c.check(
            &format!("{rel} compiles"),
            compiled[rel].ok(),
            &compiled[rel].report,
        );
        let w = p.list(rel);
        c.check(
            &format!("...and the widget list refuses {rel}"),
            w.as_ref()
                .is_err_and(|e| e.contains(id) && e.contains(want)),
            &w,
        );
    }

    // posters.tex is poster-run's paper: its test-only runtimes do not export.
    for rel in ["posters.tex", "reader-flags.tex"] {
        c.check(
            &format!("{rel} compiles"),
            compiled[rel].ok(),
            &compiled[rel].report,
        );
    }
    for rel in EXPORTS {
        export(c, &p, rel, bundles);
    }

    c.check(
        "porcelain shows no project writes",
        tree(&p.root) == before,
        "",
    );
}

/// main.tex: its sidecar, its pdf annotations, its widget list, and the
/// list's errors for a stale or missing sidecar.
fn main_paper(c: &mut Checks, p: &Paper, r: &Compiled) {
    c.check("fixture compiles", r.ok(), &r.report);
    c.check(
        "compile reports the pdf",
        r.report.pdf_url.is_some(),
        &r.report,
    );
    // The sidecar as the package wrote it: one line of 11 fields per widget.
    let text = p.sidecar("main.tex");
    c.check(
        "sidecar header",
        text.lines().next() == Some("mfw 1"),
        &text,
    );
    let records: Vec<Vec<&str>> = lines_of(&text, &["widget"])
        .iter()
        .map(|l| l.split('|').collect())
        .collect();
    c.check(
        "sidecar lists six widgets",
        records.len() == 6,
        records.len(),
    );
    c.check(
        "sidecar fields are complete",
        records.iter().all(|w| w.len() == 11),
        &records,
    );
    let by_id: HashMap<&str, &Vec<&str>> = records.iter().map(|w| (w[1], w)).collect();
    let mut ids: Vec<&str> = by_id.keys().copied().collect();
    ids.sort();
    let mut want_ids = MAIN_IDS.to_vec();
    want_ids.sort();
    c.check("sidecar widget ids", ids == want_ids, &ids);
    let mut runtimes: Vec<&str> = records.iter().map(|w| w[3]).collect();
    runtimes.sort();
    c.check(
        "sidecar runtimes",
        runtimes == ["", "chart@1", "model@1", "plotly@1", "table@1", "video@1"],
        &runtimes,
    );
    c.check(
        "sidecar alts are non-empty",
        records
            .iter()
            .all(|w| w.get(10).is_some_and(|a| !a.trim().is_empty())),
        &records,
    );
    let float = |id: &str| by_id.get(id).map(|w| (w[4], w[5]));
    c.check(
        "post-caption float captures label and figure",
        float("fig-mesh") == Some(("fig:mesh", "1")),
        float("fig-mesh"),
    );
    c.check(
        "pre-caption float stays honest",
        float("fig-clip") == Some(("", "")),
        float("fig-clip"),
    );
    c.check(
        "widgets outside a captioned float record no label or figure",
        UNFLOATED.iter().all(|id| float(id) == Some(("", ""))),
        UNFLOATED.map(float),
    );

    let (named, links) = annotations(&p.pdf("main.tex"));
    let mut names: Vec<&str> = named.iter().map(|n| n.0.as_str()).collect();
    names.sort();
    c.check(
        "pdf carries six named annotations",
        names == want_ids,
        &names,
    );
    c.check("the pdf carries no text links", !links, "");
    c.check(
        "annotation rects are well-formed",
        named.len() >= 5 && named.iter().all(|(_, r)| r.x0 < r.x1 && r.y0 < r.y1),
        named
            .iter()
            .map(|n| (n.1.x0, n.1.y0, n.1.x1, n.1.y1))
            .collect::<Vec<_>>(),
    );

    // The core joins the sidecar with the annotation rects: one typed list.
    let w = p.list("main.tex");
    c.check("widget list shows the compiled fixture", w.is_ok(), &w);
    let wl = w.map(|l| l.widgets).unwrap_or_default();
    // Both floats fit on page 1, so the pre-caption clip float sorts before
    // the inline widgets that follow.
    c.check(
        "widget list returns every widget in document order",
        wl.iter().map(|x| x.id.as_str()).eq(MAIN_IDS),
        wl.iter().map(|x| &x.id).collect::<Vec<_>>(),
    );
    c.check(
        "widget list agrees with the sidecar on type and runtime",
        wl.iter().all(|x| {
            by_id.get(x.id.as_str()).is_some_and(|w| {
                x.kind.name() == listed_type(w) && x.runtime.as_deref().unwrap_or("") == w[3]
            })
        }),
        &wl,
    );
    c.check(
        "widget rects are the pdf annotation rects",
        wl.iter().all(|x| {
            named
                .iter()
                .any(|(id, r)| *id == x.id && same_rect(r, &x.rect))
        }),
        wl.iter().map(|x| &x.rect).collect::<Vec<_>>(),
    );
    c.check(
        "widget pages and rects are well-formed",
        wl.iter()
            .all(|x| x.page >= 1 && x.rect.x0 < x.rect.x1 && x.rect.y0 < x.rect.y1),
        &wl,
    );
    let wby: HashMap<&str, &widgets::Widget> = wl.iter().map(|x| (x.id.as_str(), x)).collect();
    let typed = wby.get("fig-mesh").is_some_and(|m| {
        m.sources.len() == 1
            && m.sources[0].role == "model"
            && m.sources[0].path.as_str() == "models/mesh.glb"
    }) && wby.get("tab-results").is_some_and(|t| {
        t.options
            .iter()
            .any(|o| o.key == "pdfrows" && o.value == "2")
    }) && wby
        .get("fig-demo")
        .is_some_and(|d| d.sources.first().is_some_and(|s| s.role == "bundle"));
    c.check("widget sources and options are typed", typed, &wby);
    let clip = wby.get("fig-clip");
    c.check(
        "pre-caption widget takes its float's label and figure number",
        clip.is_some_and(|w| {
            w.label.as_deref() == Some("fig:clip") && w.figure.as_deref() == Some("2")
        }),
        clip,
    );
    c.check(
        "widgets outside a float list no label or figure",
        UNFLOATED.iter().all(|id| {
            wby.get(id)
                .is_some_and(|w| w.label.is_none() && w.figure.is_none())
        }),
        UNFLOATED.map(|id| wby.get(id)),
    );

    // A sidecar that lost track of the pdf is an error, not a shorter list.
    let path = p.sidecar_path("main.tex");
    std::fs::write(
        &path,
        format!("{text}widget|ghost|chart|chart@1|||house|p.png|spec=a.json|height=1pt|Ghost\n"),
    )
    .unwrap();
    let ws = p.list("main.tex");
    c.check(
        "stale sidecar is an error naming the id",
        ws.as_ref()
            .is_err_and(|e| e.contains("ghost") && e.contains("recompile")),
        &ws,
    );
    std::fs::remove_file(&path).unwrap();
    let wm = p.list("main.tex");
    c.check(
        "missing sidecar beside an annotated pdf is an error",
        wm.as_ref().is_err_and(|e| e.contains("no widget sidecar")),
        &wm,
    );
    std::fs::write(&path, &text).unwrap();

    match std::process::Command::new("mutool")
        .args(["draw", "-F", "txt", "-o", "-"])
        .arg(p.pdf("main.tex"))
        .output()
    {
        Ok(out) => {
            let txt = String::from_utf8_lossy(&out.stdout);
            c.check(
                "no bundle url in the text",
                !txt.contains("example.org/papers/demo"),
                &txt,
            );
            c.check(
                "no interactive mark in the text",
                !txt.contains("Interactive version"),
                &txt,
            );
            c.check(
                "table keeps the header and two rows",
                txt.contains("alpha") && txt.contains("beta"),
                &txt,
            );
            c.check(
                "table drops rows past pdfrows",
                !txt.contains("gamma") && !txt.contains("delta"),
                &txt,
            );
        }
        Err(e) => println!("skip: table row text needs mutool draw ({e})"),
    }
}

/// liveeq.tex: its records, the range warnings in its TeX log, and the
/// widget list reading them.
fn liveeq_paper(c: &mut Checks, p: &Paper, r: &Compiled) {
    c.check("live equation document compiles", r.ok(), &r.report);
    let text = p.sidecar("liveeq.tex");
    c.check(
        "live equation sidecar lines are exact",
        lines_of(&text, &["liveeq", "param", "result"])
            == [
                "liveeq|eq-decay|eq:decay|1|inline|Exponential decay with a live rate k",
                "param|eq-decay|k|0.5|0|2|0.05|2|0.50",
                "result|eq-decay|1|1|22.3|100*exp(-3*k)",
                "liveeq|eq-2|||inline|",
                "param|eq-2|x|1|0|10|1|0|1",
                "result|eq-2|1|2|0.00|ln(x)",
            ],
        &text,
    );
    let log = p.tex_log("liveeq.tex");
    c.check(
        "a result undefined in its range warns",
        log.contains("result 1 of eq-2 is undefined at x = 0"),
        "",
    );
    c.check(
        "a result that outgrows its static value warns",
        log.contains("result 1 of eq-decay shows 100.0"),
        "",
    );
    let lw = p.list("liveeq.tex");
    c.check(
        "the widget list reads live equation records",
        lw.is_ok(),
        &lw,
    );
}

/// Export `rel` in both profiles into `bundles/<stem>/`; every converted
/// placeholder must join a widget record.
fn export(c: &mut Checks, p: &Paper, rel: &str, bundles: &Path) {
    let count = p.list(rel).map(|l| l.widgets.len()).unwrap_or(usize::MAX);
    let dir = bundles.join(rel.trim_end_matches(".tex"));
    std::fs::create_dir_all(&dir).unwrap();
    for (profile, name, reader) in [
        (BundleProfile::Folder, "folder", "folder/index.html"),
        (BundleProfile::SingleFile, "single.html", "single.html"),
    ] {
        let dest = dir.join(name);
        let r = bundle::export_bundle(
            &p.cx,
            p.id,
            rel_path(rel),
            &dest.to_string_lossy(),
            profile,
            None,
        );
        c.check(&format!("{rel}: {name} export succeeds"), r.is_ok(), &r);
        let joined = r.as_ref().is_ok_and(|r| {
            !r.warnings
                .iter()
                .any(|w| w.kind == BundleWarningKind::WidgetJoin)
        });
        let html = std::fs::read_to_string(dir.join(reader)).unwrap_or_default();
        c.check(
            &format!("{rel}: {name} converted placeholders join the widget records"),
            joined
                && html.contains("<article class=\"ltx_document\">")
                && html.matches("data-widget=").count() == count,
            &r,
        );
    }
}

/// liveeq-vectors.py: every shared case of `expr.vectors.json` through the
/// package's l3fp path in one compile. Each value must show the expected
/// text (empty when undefined), each reject marked tex refused.
fn vectors(c: &mut Checks, cx: &Core, dir: &Path) {
    const DRIVER: &str = r"\documentclass{article}
\usepackage{maleficium-interactive}
\ExplSyntaxOn
\ior_new:N \l_cases_ior
\ior_open:Nn \l_cases_ior { cases.txt }
\int_zero:N \l_tmpa_int
\ior_str_map_inline:Nn \l_cases_ior {
  \int_incr:N \l_tmpa_int
  \seq_set_split:Nnn \l_tmpb_seq { ; } {#1}
  \exp_args:Nx \str_if_eq:nnTF { \seq_item:Nn \l_tmpb_seq { 1 } } { V }
    {
      \exp_args:Nxx \mfw_leq_check:nn { \seq_item:Nn \l_tmpb_seq { 2 } } { \seq_item:Nn \l_tmpb_seq { 3 } }
      \str_if_empty:NTF \l_mfw_leq_err_str
        {
          \use:x { \exp_not:N \mfw_leq_eval:nnn
            { \seq_item:Nn \l_tmpb_seq { 2 } } { \seq_item:Nn \l_tmpb_seq { 4 } } { \seq_item:Nn \l_tmpb_seq { 5 } } }
          \iow_term:x { LEQ | \int_use:N \l_tmpa_int | OUT | \l_mfw_leq_out_tl | }
        }
        { \iow_term:x { LEQ | \int_use:N \l_tmpa_int | ERR | \l_mfw_leq_err_str | } }
    }
    {
      \exp_args:Nxx \mfw_leq_check:nn { \seq_item:Nn \l_tmpb_seq { 2 } } { \seq_item:Nn \l_tmpb_seq { 3 } }
      \iow_term:x { LEQ | \int_use:N \l_tmpa_int | ERR | \l_mfw_leq_err_str | }
    }
}
\ExplSyntaxOff
\begin{document}
cases done
\end{document}
";
    let v: serde_json::Value = serde_json::from_slice(
        &std::fs::read(repo().join("embed-runtime/src/expr.vectors.json")).unwrap(),
    )
    .unwrap();
    // One line per case: V;expr;names;k=v,...;places or R;expr;names.
    let mut lines = Vec::new();
    let mut want = Vec::new();
    for case in v["values"].as_array().unwrap() {
        let vars = case["vars"].as_object().unwrap();
        let names: Vec<&str> = vars.keys().map(String::as_str).collect();
        let assigns: Vec<String> = vars.iter().map(|(k, x)| format!("{k}={x}")).collect();
        lines.push(format!(
            "V;{};{};{};{}",
            case["expr"].as_str().unwrap(),
            names.join(","),
            assigns.join(","),
            case["places"]
        ));
        want.push((
            case["expr"].as_str().unwrap(),
            Some(case["out"].as_str().unwrap_or("")),
        ));
    }
    for case in v["rejects"].as_array().unwrap() {
        if case["tex"] == true {
            let names: Vec<&str> = case["names"]
                .as_array()
                .unwrap()
                .iter()
                .map(|n| n.as_str().unwrap())
                .collect();
            lines.push(format!(
                "R;{};{}",
                case["expr"].as_str().unwrap(),
                names.join(",")
            ));
            want.push((case["expr"].as_str().unwrap(), None));
        }
    }
    assert!(
        lines
            .iter()
            .all(|l| !l.contains('\n') && l.matches(';').count() <= 4)
    );

    std::fs::create_dir_all(dir).unwrap();
    std::fs::copy(sty(), dir.join("maleficium-interactive.sty")).unwrap();
    std::fs::write(dir.join("cases.txt"), lines.join("\n") + "\n").unwrap();
    std::fs::write(dir.join("main.tex"), DRIVER).unwrap();
    maleficium_core::grant_root(cx, "lv", &dir.to_string_lossy()).unwrap();
    let p = Paper {
        cx: cx.clone(),
        id: "lv",
        root: dir.to_path_buf(),
    };
    let r = p.compile("main.tex");
    c.check("the vector driver compiles", r.ok(), &r.text);
    let log = p.tex_log("main.tex");
    let re = regex::Regex::new(r"(?m)^LEQ\|(\d+)\|(OUT|ERR)\|(.*)\|$").unwrap();
    let got: HashMap<usize, (&str, &str)> = re
        .captures_iter(&log)
        .map(|m| {
            let (_, [n, kind, text]) = m.extract();
            (n.parse().unwrap(), (kind, text))
        })
        .collect();
    let bad: Vec<String> = want
        .iter()
        .enumerate()
        .filter_map(|(i, (expr, out))| {
            let g = got.get(&(i + 1));
            let ok = match out {
                Some(out) => g == Some(&("OUT", *out)),
                None => g.is_some_and(|(kind, text)| *kind == "ERR" && !text.is_empty()),
            };
            (!ok).then(|| format!("{expr:?}: want {out:?} (None: a refusal), got {g:?}"))
        })
        .collect();
    c.check(
        &format!("all {} cases agree with l3fp", want.len()),
        bad.is_empty(),
        &bad,
    );
}
