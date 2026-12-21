//! The fixture papers of `e2e/fixtures/interactive/` through the real engine:
//! every paper compiles or fails naming its cause, the sidecar and the widget
//! list read as the papers say, the live-equation vectors agree with l3fp, and
//! the exportable papers export in both profiles into `target/papers-bundles/`
//! with each converted widget placeholder joined to its record and the
//! runtime warnings they expect, over the sample runtimes installed and approved.
//! `make test-papers` runs it with `MFW_ENGINE` set.

use maleficium_core::bundle::{self, BundleExported, BundleProfile, BundleWarningKind};
use maleficium_core::widget_approval::{
    Reader, RuntimeDecision, RuntimeDecisionParams, Users, WidgetApprovalStatus, Writer,
};
use maleficium_core::widgets::{
    self, Contents, Measure, Meta, Paper, PdfLink, ReaderFlags, Widget, WidgetList, WidgetRect,
};
use maleficium_core::{
    CompileOutcome, Core, CoreConfig, EngineCfg, compile, os_dirs, out_dir_for, outputs_of,
};

use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{Array, Dict, Rect, String as PdfString};
use serde::Deserialize;
use serde_json::json;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use typed_path::Utf8UnixPath;

/// Push `<name>: <detail>` onto the failures unless `ok`.
macro_rules! check {
    ($c:expr, $name:expr, $ok:expr, $detail:expr) => {
        if !$ok {
            $c.push(format!("{}: {:?}", $name, $detail));
        }
    };
}

const IP: &str = "ip";

const FAILS: &str = r"bad-duplicate.tex: Duplicate widget id
bad-id.tex: must match [a-z0-9]
bad-builtin-option.tex: table widgets take no option `zoom'
bad-builtin-comma.tex: character `,' is not allowed in columns
bad-origins.tex: framedomains= `http://a.example.org' is malformed
bad-origins-type.tex: framedomains= does not apply to video widgets
bad-size.tex: size= `large' is malformed
bad-runtime-missing.tex: \interactiveruntime needs runtime=<name>@<major>
bad-runtime-ref.tex: runtime= `Stl_Viewer' must be <name>@<major>: a lowercase letter, 1 to 39 letters, digits or dashes, then @ and a major version 1 to 9999
bad-runtime-reserved.tex: runtime name `html' is reserved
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
bad-liveeq-outside.tex: \liveresult is only allowed inside liveequation
bad-liveeq-undefined.tex: is undefined at the defaults: `ln(k)'
bad-contents.tex: Contents flag `sideways' must be left, margin, top, inline or off
bad-measure.tex: Measure flag `huge' must be narrow, default, wide or full";
/// The papers that compile but whose widget list refuses them:
/// `<paper>: <words>|<words>`, every part in the refusal.
const REFUSED: &str = r"builtin-option-type.tex: fig-yes|option loop=`yes` is not a boolean
bad-option.tex: runtime model@1 has no option `zoom`
bad-param.tex: camera";

/// The papers that export, by stem; posters.tex (poster-run's paper) only
/// compiles.
const EXPORTS: &str = "main liveeq plain runtime runtime-noposter builtin-options reader-flags \
    kit wasm params extends html-origins video missing-poster";

/// The runtime warnings exports give, in order: `<stem>: <words>`; no others.
const WARNS: &str = "runtime: runtime stl-viewer@1 is not installed
runtime-noposter: runtime stl-viewer@1 is not installed
missing-poster: runtime stl-viewer@1 is not installed";

/// The sample runtimes installed in the project, with the kit modules the
/// kit paper has them list, and the paper approving each live one.
const RUNTIMES: [(&str, &[&str], &str); 4] = [
    ("heatmap@1", &["controls", "axes"], "runtime.tex"),
    ("wasm-sum@1", &["axes", "tooltip"], "wasm.tex"),
    ("series@1", &[], "params.tex"),
    ("chart-tip@1", &[], "extends.tex"),
];

/// Sidecar lines papers must write exactly: a paper, then its lines of those kinds.
const EXACT: &str = r"runtime.tex
widget|fig-part|custom|stl-viewer@1|||house|figures/runtime-poster.png|primary=models/mesh.glb,texture=figures/runtime-texture.png,labels=data/results.csv|height=170.71652pt,color=accent,autorotate=true,expr=a=b,ratio=0.5|Orbitable flange
widget|fig-heat|custom|heatmap@1|||house|figures/chart.png|primary=data/grid.csv|height=142.26378pt,scheme=div|A heatmap
runtime-noposter.tex
widget|fig-noposter|custom|stl-viewer@1|||house||primary=models/mesh.glb|height=170.71652pt|Orbitable flange
liveeq.tex
liveeq|eq-decay|eq:decay|1|inline|Exponential decay with a live rate k
param|eq-decay|k|0.5|0|2|0.05|2|0.50
result|eq-decay|1|1|22.3|100*exp(-3*k)
liveeq|eq-2|||inline|
param|eq-2|x|1|0|10|1|0|1
result|eq-2|1|2|0.00|ln(x)
liveeq|eq-const|||inline|
result|eq-const|1|0|1|exp(0)";

/// The playground paper's widgets: `<id> <type> <runtime> <label>`, `-` for none.
const PG: &str = "fig-model model model@1 fig:model
fig-model-pose model model@1 fig:model-pose
fig-video video video@1 fig:video
fig-video-remote video video@1 fig:video-remote
tab-results table table@1 tab:results
fig-chart chart chart@1 fig:chart
fig-chart-split chart chart@1 fig:chart-split
fig-chart-styled chart chart@1 fig:chart-styled
fig-plotly-tradeoff plotly plotly@1 fig:plotly-tradeoff
fig-plotly-latency plotly plotly@1 fig:plotly-latency
fig-html custom html:widgets/demo fig:html
fig-bridge custom html:widgets/bridge fig:bridge
fig-framed custom html:widgets/framed fig:framed
fig-wave custom wave@1 fig:wave
chart-bare chart chart@1 -
chart-inline chart chart@1 -
fig-pair-a chart chart@1 fig:pair-a
fig-pair-b chart chart@1 fig:pair-b
fig-cutoff chart chart@1 fig:cutoff
fig-smooth custom smooth@1 fig:smooth
fig-kernel custom chart-kernel@1 fig:kernel
fig-lag custom lag-readout@1 fig:lag
fig-steps chart chart@1 fig:steps";

/// More of what the playground's widget list says, by id: each field as
/// given (null: absent); `options` lists keys that must hold these values
/// (`*`: any value).
const PG_LIST: &str = r##"{
"fig-model": {"sources": [{"role": "model", "path": "models/mesh.glb"}]},
"fig-model-pose": {"sources": [{"role": "model", "path": "models/mesh.glb"}], "options": {"size": "640x480", "background": "#ffffff", "camera": "*"}},
"fig-video": {"options": {"loop": "true", "muted": "true"}},
"fig-video-remote": {"options": {"remote": "https://example.org/media/clip.mp4", "sha256": "20ae41ca929a117aa92fd403bff6fd7734b5d97ff223d91f7873d7d62050f738", "at": "1"}},
"tab-results": {"options": {"pdfrows": "3", "sort": "accuracy desc", "filter": "ours", "columns": "method;accuracy;latency", "format": "accuracy=fixed:2;latency=fixed:0", "maxrows": "3"}},
"fig-chart": {"options": {"scale": "2"}},
"fig-plotly-tradeoff": {"options": {"scale": "2"}},
"fig-chart-split": {"sources": [{"role": "spec", "path": "charts/compare.vl.json"}, {"role": "data", "path": "data/accuracy.csv"}, {"role": "data", "path": "data/latency.csv"}]},
"fig-chart-styled": {"poster": "figures/chart-poster.png", "plate": "#FFF4E0", "options": {"width": "*"}},
"fig-wave": {"sources": [{"role": "greeting", "path": "words/greeting.txt"}], "plate": "#1A1233", "options": {"width": "*"}},
"fig-smooth": {"sources": [{"role": "data", "path": "data/loss.csv"}]},
"fig-kernel": {"sources": [{"role": "spec", "path": "charts/kernel.vl.json"}]},
"fig-lag": {"sources": []},
"fig-html": {"sources": []},
"fig-bridge": {"poster": "figures/bridge-poster.png"},
"chart-bare": {"label": null},
"chart-inline": {"label": null},
"fig-pair-a": {"sources": [{"role": "spec", "path": "charts/ablation.vl.json"}]},
"fig-pair-b": {"sources": [{"role": "spec", "path": "charts/ablation.vl.json"}]}
}"##;

/// The playground's live equations, then its document params, docrefs and binds.
const PG_SIDECAR: &str = "liveeq: eq-binary-entropy eq-parabola eq-margin eq-gap eq-lag
docparam|cutoff|0.80|0.70|0.90|0.01|2|0.80
docref|eq-margin|cutoff
docref|eq-gap|cutoff
bind|fig-cutoff|cutoff|cutoff
docparam|window|5|1|25|1|0|5
docref|eq-lag|window
bind|fig-smooth|window|window
bind|fig-smooth|steps|steps
bind|fig-kernel|window|window
bind|fig-lag|window|window
bind|fig-steps|brush|steps";

const MAIN_IDS: &str = "fig-mesh fig-clip tab-results fig-chart fig-plotly fig-demo";
const UNFLOATED: &str = "tab-results fig-chart fig-plotly fig-demo";

fn table(t: &'static str) -> impl Iterator<Item = (&'static str, &'static str)> {
    t.lines().map(|l| l.split_once(": ").unwrap())
}

fn path(rel: &str) -> &Utf8UnixPath {
    Utf8UnixPath::new(rel)
}

/// `rel`'s compile outputs, extension left off: `<outdir>/<stem>`.
fn out(cx: &Core, id: &str, rel: &str) -> PathBuf {
    let o = outputs_of(cx, id, path(rel)).unwrap();
    o.outdir.join(o.main_file.trim_end_matches(".tex"))
}

fn read(p: &Path, ext: &str) -> String {
    std::fs::read_to_string(p.with_extension(ext)).unwrap_or_default()
}

/// Compile `rel`: the outcome, and every line the compile printed.
fn compile(cx: &Core, id: &str, rel: &str) -> (CompileOutcome, String) {
    let job = compile::start(
        cx,
        id,
        path(rel),
        compile::COMPILE_TIMEOUT_SECS,
        maleficium_events::Actor::User,
    )
    .unwrap_or_else(|e| panic!("{rel}: {e}"))
    .job;
    let (r, lines) = loop {
        let rec = compile::poll(cx, &job, compile::MAX_POLL_WAIT_MS, 1)
            .unwrap_or_else(|e| panic!("{rel}: {e}"));
        match rec.outcome {
            Some(compile::JobOutcome::Compile(outcome)) => break (outcome, rec.lines),
            Some(other) => panic!("{rel}: not a compile: {other:?}"),
            None => {}
        }
    };
    let mut text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    text.push_str(&r.message);
    (r, text)
}

fn list(cx: &Core, rel: &str) -> Result<WidgetList, String> {
    widgets::listed(cx, IP, path(rel))
}

fn repo() -> PathBuf {
    dunce::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")).unwrap()
}

fn sty() -> PathBuf {
    repo().join("embed-runtime/tex/maleficium-interactive.sty")
}

/// Every file under `from` with its bytes, each copied under `to` when given.
fn walk(from: &Path, to: Option<&Path>) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    for e in std::fs::read_dir(from).unwrap() {
        let p = e.unwrap().path();
        let dest = to.map(|t| t.join(p.file_name().unwrap()));
        if p.is_dir() {
            dest.iter()
                .for_each(|d| std::fs::create_dir_all(d).unwrap());
            files.extend(walk(&p, dest.as_deref()));
        } else {
            let bytes = std::fs::read(&p).unwrap();
            dest.iter().for_each(|d| std::fs::write(d, &bytes).unwrap());
            files.insert(p, bytes);
        }
    }
    files
}

/// The `mfw:` annotations of a pdf with their rects, and whether any
/// annotation is a uri link.
fn annotations(pdf: &Path) -> (Vec<(String, Rect)>, bool) {
    let pdf = Pdf::new(std::fs::read(pdf).unwrap()).unwrap();
    let (mut named, mut links) = (Vec::new(), false);
    for page in pdf.pages().iter() {
        for a in page
            .raw()
            .get::<Array>("Annots")
            .iter()
            .flat_map(|a| a.iter::<Dict>())
        {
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
    let engine = std::env::var_os("MFW_ENGINE").unwrap_or_default();
    assert!(
        !engine.is_empty() && std::env::var_os("SOURCE_DATE_EPOCH").is_some(),
        "set MFW_ENGINE to the engine and SOURCE_DATE_EPOCH (make test-papers does)"
    );
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let (scratch, bundles) = (
        tmp.join("papers"),
        tmp.parent().unwrap().join("papers-bundles"),
    );
    let roots = [
        scratch.join("proj"),
        scratch.join("vectors"),
        scratch.join("playground"),
    ];
    for d in [&scratch, &bundles] {
        if d.exists() {
            std::fs::remove_dir_all(d).unwrap();
        }
    }
    let roots = roots.map(|d| {
        std::fs::create_dir_all(&d).unwrap();
        dunce::canonicalize(d).unwrap()
    });
    let cx = Core::new(CoreConfig {
        dirs: os_dirs(Some(&scratch.join("data"))),
        engine: EngineCfg::from_env(),
        poster_exe: None,
    });
    // The cache may be shared: a run never reads an earlier run's outputs.
    for r in &roots {
        let o = out_dir_for(cx.dirs().cache(), &r.to_string_lossy());
        if o.exists() {
            std::fs::remove_dir_all(o).unwrap();
        }
    }
    let mut c = Vec::new();
    interactive(&mut c, &cx, &roots[0], &bundles);
    vectors(&mut c, &cx, &roots[1]);
    playground(&mut c, &cx, &roots[2], &bundles.join("playground"));
    assert!(c.is_empty(), "{} checks failed:\n{}", c.len(), c.join("\n"));
}

/// The fixture papers compiled, listed and checked, then exported.
fn interactive(c: &mut Vec<String>, cx: &Core, root: &Path, bundles: &Path) {
    let fixture = repo().join("e2e/fixtures/interactive");
    walk(&fixture, Some(root));
    // A project holds its own package: copy the canonical file in, as a template does.
    std::fs::copy(sty(), root.join("maleficium-interactive.sty")).unwrap();
    for (r, kit, _) in RUNTIMES {
        let dir = root.join("runtimes").join(r);
        std::fs::create_dir_all(&dir).unwrap();
        walk(&repo().join("embed-runtime/samples").join(r), Some(&dir));
        if !kit.is_empty() {
            let json = dir.join("runtime.json");
            let mut m: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&json).unwrap()).unwrap();
            m["kit"] = json!({"version": "m-kit@1", "modules": kit});
            std::fs::write(&json, m.to_string()).unwrap();
        }
    }
    // A committed widget.json may not name loopback (necro): html-origins'
    // fig-embed declares its origin here.
    let embed = r#"{"csp": {"frameDomains": ["https://127.0.0.1:47601"]}}"#;
    std::fs::write(root.join("widgets/embed/widget.json"), embed).unwrap();
    let before = walk(root, None);
    let granted = maleficium_core::grant_root(cx, IP, &root.to_string_lossy());
    check! {c, "grant project root", granted.as_deref() == Ok(root), granted}
    let same = std::fs::read(root.join("maleficium-interactive.sty")).unwrap()
        == std::fs::read(sty()).unwrap();
    check! {c, "the project holds the package, identical to the canonical source", same, ""}

    let mut papers: Vec<String> = walk(&fixture, None)
        .into_keys()
        .filter(|p| p.parent() == Some(&fixture) && p.extension().is_some_and(|e| e == "tex"))
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    let exports = EXPORTS.split_whitespace().map(|s| format!("{s}.tex"));
    let mut expected: Vec<String> = table(FAILS)
        .chain(table(REFUSED))
        .map(|f| f.0.to_string())
        .chain(exports)
        .chain(["posters.tex".into()])
        .collect();
    papers.sort();
    expected.sort();
    check! {c, "every fixture paper has an expectation", papers == expected, papers}

    let wn = list(cx, "bad-id.tex");
    check! {c, "widget list before any compile is an error", wn.as_ref().is_err_and(|e| e.contains("compile it first")), wn}
    let wu = widgets::listed(cx, "nope", path("main.tex"));
    check! {c, "widget list refuses unknown roots", wu.is_err(), wu}
    let early = root.with_file_name("early");
    let e = export_to(cx, "main.tex", &early, BundleProfile::Folder);
    check! {c, "export before any compile is refused and writes nothing", e.as_ref().is_err_and(|e| e.contains("compile it first")) && !early.exists(), e}

    let compiled: HashMap<&str, (CompileOutcome, String)> = expected
        .iter()
        .map(|rel| (rel.as_str(), compile(cx, IP, rel)))
        .collect();
    for (rel, (r, _)) in compiled
        .iter()
        .filter(|(rel, _)| !table(FAILS).any(|f| f.0 == **rel))
    {
        check! {c, format!("{rel} compiles and reports its pdf"), r.failure.is_none() && r.pdf_path.is_some(), r}
    }
    for (rel, want) in table(FAILS) {
        let (r, text) = &compiled[rel];
        check! {c, format!("{rel} fails"), r.failure.is_some(), r}
        check! {c, format!("{rel} names the cause"), text.contains(want), text}
        check! {c, format!("{rel} writes no pdf"), r.pdf_path.is_none(), r.pdf_path}
    }
    let mut exact: Vec<(&str, Vec<&str>)> = Vec::new();
    for l in EXACT.lines() {
        match l.strip_suffix(".tex") {
            Some(_) => exact.push((l, Vec::new())),
            None => exact.last_mut().unwrap().1.push(l),
        }
    }
    for (rel, want) in exact {
        let kinds: Vec<&str> = want.iter().filter_map(|l| l.split('|').next()).collect();
        let got = read(&out(cx, IP, rel), "mfw");
        check! {c, format!("{rel} sidecar lines are exact"), lines_of(&got, &kinds) == want, got}
    }
    main_paper(c, cx);

    // A poster= naming no file, and a video with neither poster= nor at=,
    // warn and leave a placeholder; the compile goes on.
    let (r, _) = &compiled["missing-poster.tex"];
    let log = read(&out(cx, IP, "missing-poster.tex"), "log").replace('\n', "");
    check! {c, "a poster= naming no file warns", log.contains("Poster `figures/gone.png' not found") && log.contains("Poster `figures/no-such.png' not found"), ""}
    check! {c, "only the video with no poster= at all warns of neither poster= nor at=", log.matches("A video with neither poster= nor at= has no poster").count() == 1, ""}
    let side = read(&out(cx, IP, "missing-poster.tex"), "mfw");
    check! {c, "a missing poster is left out of the sidecar", lines_of(&side, &["widget"]).iter().all(|l| l.split('|').nth(7) == Some("")), side}
    // Each warning sits on its widget's line of the source, once.
    let on = |start: &str, end: &str, file: &str, line: u32| {
        let hits: Vec<_> = r
            .diagnostics
            .iter()
            .filter(|d| d.message.starts_with(start) && d.message.ends_with(end))
            .collect();
        hits.len() == 1
            && hits[0].line == line
            && hits[0].path.as_ref().is_some_and(|p| p.as_str() == file)
    };
    let lost = |id: &str, path: &str, line: u32| {
        on(
            &format!("widget {id}: poster= file not found: {path}"),
            path,
            "missing-poster.tex",
            line,
        ) && !r.diagnostics.iter().any(|d| {
            d.message
                .starts_with(&format!("widget {id} has no poster: "))
        })
    };
    check! {c, "a poster= naming no file warns once on its widget in the compile's diagnostics", lost("gone", "figures/gone.png", 6) && lost("gone-rt", "figures/no-such.png", 8), r.diagnostics}
    check! {c, "a widget left with a placeholder warns on its line of the file the paper inputs", on("widget no-still has no poster: ", "the PDF shows a placeholder", "parts/no-still.tex", 2), r.diagnostics}

    // A live equation warns of results undefined in a param's range or that
    // outgrow their static value; the widget list reads its records.
    let log = read(&out(cx, IP, "liveeq.tex"), "log");
    check! {c, "a result undefined in its range warns", log.contains("result 1 of eq-2 is undefined at x = 0"), ""}
    check! {c, "a result that outgrows its static value warns", log.contains("result 1 of eq-decay shows 100.0"), ""}
    let lw = list(cx, "liveeq.tex");
    check! {c, "the widget list reads live equation records", lw.is_ok(), lw}
    let wp = list(cx, "plain.tex");
    check! {c, "package-free document lists no widgets", wp.as_ref().is_ok_and(|l| l.widgets.is_empty()), wp}

    // A built-in macro passes its runtime.json options through as written.
    let bw = list(cx, "builtin-options.tex")
        .map(|l| l.widgets)
        .unwrap_or_default();
    let opts = |id: &str| -> BTreeMap<&str, &str> {
        bw.iter()
            .filter(|w| w.id == id)
            .flat_map(|w| &w.options)
            .map(|o| (o.key.as_str(), o.value.as_str()))
            .collect()
    };
    let lp = opts("fig-loop");
    check! {c, "video options ride to the widget list", lp.get("loop") == Some(&"true") && lp.get("muted") == Some(&"true"), lp}
    let ts = opts("tab-sorted");
    let want = [
        ("pdfrows", "2"),
        ("sort", "score desc"),
        ("columns", "name;score"),
        ("format", "score=fixed:1"),
        ("maxrows", "3"),
    ];
    check! {c, "table options ride to the widget list as written", want.iter().all(|(k, v)| ts.get(k) == Some(v)), ts}
    // A mistyped built-in option, or a key a hookless built-in's runtime does
    // not declare, still compiles; the widget list refuses it.
    for (rel, words) in table(REFUSED) {
        let w = list(cx, rel);
        check! {c, format!("the widget list refuses {rel}"), w.as_ref().is_err_and(|e| words.split('|').all(|x| e.contains(x))), w}
    }

    let want = ["47601", "47602"].map(|p| Some(vec![format!("https://127.0.0.1:{p}")]));
    let st = Reader(cx)
        .status(IP, path("html-origins.tex"))
        .map(|s| s.runtimes);
    let awaiting: Vec<_> = st
        .iter()
        .flatten()
        .map(|s| match s {
            WidgetApprovalStatus::ApprovalRequired(r) => {
                Some(r.declared_origins.frame_domains.clone())
            }
            WidgetApprovalStatus::Approved(_) => None,
        })
        .collect();
    check! {c, "both html folders await approval with their own declared origins", awaiting == want, st}

    // The user approves the runtimes the live papers run.
    for (r, _, rel) in RUNTIMES {
        let d = Reader(cx).check(IP, r, &Users::default()).and_then(|k| {
            let p = RuntimeDecisionParams {
                root_id: IP.into(),
                main_rel: rel.into(),
                runtime: r.into(),
                digest: k.snapshot.digest,
                decision: RuntimeDecision::Approved,
            };
            Writer(cx).decide(&p)
        });
        check! {c, format!("approve {r}"), d.is_ok(), d}
    }
    for stem in EXPORTS.split_whitespace() {
        export(c, cx, stem, &bundles.join(stem));
    }
    let page = std::fs::read_to_string(bundles.join("main/folder/index.html")).unwrap_or_default();
    let alt = page
        .split_once("<figure id=\"fig-plotly\"")
        .and_then(|(_, f)| f.split_once("</figure>"))
        .is_some_and(|(f, _)| f.contains(" alt=\"\">"));
    check! {c, "main: a widget without alt= has an empty img alt", alt, ""}
    reader_flags(c, cx, &bundles.join("reader-flags/folder"));
    framed(c, &bundles.join("html-origins"));

    // SOURCE_DATE_EPOCH (make test-papers sets it): a second compile and
    // export of main.tex is byte-identical to the first.
    let (r, _) = compile(cx, IP, "main.tex");
    let again = root.with_file_name("again");
    std::fs::create_dir_all(&again).unwrap();
    let e = [
        (BundleProfile::Folder, "folder"),
        (BundleProfile::SingleFile, "single.html"),
    ]
    .map(|(p, name)| export_to(cx, "main.tex", &again.join(name), p));
    let first = walk(&bundles.join("main"), None).into_values();
    let same = e.iter().all(Result::is_ok) && first.eq(walk(&again, None).into_values());
    check! {c, "a second compile and export of main.tex is byte-identical", r.failure.is_none() && same, e}
    check! {c, "porcelain shows no project writes", walk(root, None) == before, ""}
}

/// Export `rel` to `dest` in `profile`.
fn export_to(
    cx: &Core,
    rel: &str,
    dest: &Path,
    profile: BundleProfile,
) -> Result<BundleExported, String> {
    bundle::export_bundle(cx, IP, path(rel), &dest.to_string_lossy(), profile)
}

/// The first content security policy in `html`.
fn policy(html: &str) -> &str {
    let tag = "<meta http-equiv=\"Content-Security-Policy\" content=\"";
    html.split_once(tag)
        .and_then(|(_, r)| r.split_once('"'))
        .map_or("", |(p, _)| p)
}

/// html-origins' bundles: the manifest records each widget's declared
/// origin (A for fig-embed, B for fig-macro) as its csp, each widget's
/// policy frames its own and never U, the single-file reader's frame-src is
/// the union, the folder reader's 'self'.
fn framed(c: &mut Vec<String>, dir: &Path) {
    let [a, b, u] = [47601, 47602, 47603].map(|p| format!("https://127.0.0.1:{p}"));
    let html = |p: &str| std::fs::read_to_string(dir.join(p)).unwrap_or_default();
    let m: serde_json::Value =
        serde_json::from_str(&html("folder/manifest.json")).unwrap_or_default();
    let got: Vec<serde_json::Value> = m["widgets"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|w| json!([w["id"], w["csp"], w["options"]["framedomains"]]))
        .collect();
    let csp = |o: &str| json!({"connectDomains": [], "resourceDomains": [], "frameDomains": [o]});
    let want = [
        json!(["fig-embed", csp(&a), null]),
        json!(["fig-macro", csp(&b), null]),
    ];
    check! {c, "html-origins: the manifest records each widget's origins as its csp", got == want, got}
    let single = html("single.html");
    let island = single
        .split_once(r#"<script type="application/json" id="mfw-widgets">"#)
        .and_then(|(_, r)| r.split_once("</script>"))
        .map_or("{}", |(j, _)| j);
    let docs: HashMap<String, String> = serde_json::from_str(island).unwrap_or_default();
    for (id, own, other) in [("fig-embed", &a, &b), ("fig-macro", &b, &a)] {
        let folder = html(&format!("folder/widgets/{id}/index.html"));
        for (profile, doc) in [
            ("folder", &folder),
            ("single-file", docs.get(id).unwrap_or(&String::new())),
        ] {
            let p = policy(doc);
            let ok = p.contains(&format!("frame-src {own};"))
                && !p.contains(other.as_str())
                && !p.contains(&u);
            check! {c, format!("html-origins: {profile} {id} frames {own} only"), ok, p}
        }
    }
    let folder = html("folder/index.html");
    for (profile, reader, want) in [
        ("folder", &folder, "'self'".into()),
        ("single-file", &single, format!("{a} {b}")),
    ] {
        let p = policy(reader);
        let ok = p.contains(&format!("frame-src {want}"))
            && p.matches("frame-src").count() == 1
            && !p.contains(&u);
        check! {c, format!("html-origins: the {profile} reader's frame-src is {want}"), ok, p}
    }
}

/// main.tex: its sidecar, its pdf annotations and text, its widget list,
/// and the list's errors for a stale or missing sidecar.
fn main_paper(c: &mut Vec<String>, cx: &Core) {
    let out = out(cx, IP, "main.tex");
    let text = read(&out, "mfw");
    let pdf = std::fs::read(out.with_extension("pdf")).unwrap_or_default();
    let paper = Paper::parse(&text, Some(pdf));
    check! {c, "the sidecar and the pdf parse as one paper", paper.is_ok(), paper}
    let records = paper.map(|p| p.widgets).unwrap_or_default();
    let by_id: HashMap<&str, &Widget> = records.iter().map(|w| (w.id.as_str(), w)).collect();
    let mut want_ids: Vec<&str> = MAIN_IDS.split_whitespace().collect();
    check! {c, "the paper's widgets are the document's, in document order", records.iter().map(|w| w.id.as_str()).eq(want_ids.iter().copied()), records}
    want_ids.sort();
    let mut runtimes: Vec<&str> = records
        .iter()
        .filter_map(|w| w.runtime.as_deref())
        .collect();
    runtimes.sort();
    check! {c, "the paper's runtimes", runtimes == ["chart@1", "html:widgets/demo", "model@1", "plotly@1", "table@1", "video@1"], runtimes}
    check! {c, "the paper's alts are as given, fig-plotly's empty", records.iter().all(|w| w.alt.is_empty() == (w.id == "fig-plotly")), records}
    let log = read(&out, "log");
    check! {c, "a widget without alt= warns", log.contains("widget fig-plotly has no alt="), ""}
    let float = |id: &str| {
        by_id
            .get(id)
            .map(|w| (w.label.as_deref(), w.figure.as_deref()))
    };
    check! {c, "post-caption float captures label and figure", float("fig-mesh") == Some((Some("fig:mesh"), Some("1"))), float("fig-mesh")}
    check! {c, "pre-caption float fills its label and figure", float("fig-clip") == Some((Some("fig:clip"), Some("2"))), float("fig-clip")}
    check! {c, "widgets outside a captioned float record no label or figure", UNFLOATED.split_whitespace().all(|id| float(id) == Some((None, None))), text}

    let (named, links) = annotations(&out.with_extension("pdf"));
    let mut names: Vec<&str> = named.iter().map(|n| n.0.as_str()).collect();
    names.sort();
    check! {c, "pdf carries six named annotations", names == want_ids, names}
    check! {c, "the pdf carries no text links", !links, ""}
    check! {c, "annotation rects are well-formed", named.len() >= 5 && named.iter().all(|(_, r)| r.x0 < r.x1 && r.y0 < r.y1), named.len()}

    // The core joins the sidecar with the annotation rects: one typed list.
    // Both floats fit on page 1, so the pre-caption clip float sorts before
    // the inline widgets that follow.
    let w = list(cx, "main.tex");
    check! {c, "widget list shows the compiled fixture", w.is_ok(), w}
    let wl = w.map(|l| l.widgets).unwrap_or_default();
    check! {c, "widget list returns every widget in document order", wl.iter().map(|x| x.id.as_str()).eq(MAIN_IDS.split_whitespace()), wl}
    let agrees = |x: &Widget| {
        by_id
            .get(x.id.as_str())
            .is_some_and(|w| x.kind == w.kind && x.runtime == w.runtime)
    };
    check! {c, "widget list agrees with the paper on type and runtime", wl.iter().all(agrees), wl}
    check! {c, "widget rects are the pdf annotation rects", wl.iter().all(|x| named.iter().any(|(id, r)| *id == x.id && same_rect(r, &x.rect))), wl}
    check! {c, "widget pages and rects are well-formed", wl.iter().all(|x| x.page >= 1 && x.rect.x0 < x.rect.x1 && x.rect.y0 < x.rect.y1), wl}
    let wby: HashMap<&str, &Widget> = wl.iter().map(|x| (x.id.as_str(), x)).collect();
    let mesh = wby.get("fig-mesh").is_some_and(|m| {
        m.sources.len() == 1
            && m.sources[0].role == "model"
            && m.sources[0].path.as_str() == "models/mesh.glb"
    });
    let rows = wby.get("tab-results").is_some_and(|t| {
        t.options
            .iter()
            .any(|o| o.key == "pdfrows" && o.value == "2")
    });
    let demo = wby.get("fig-demo").is_some_and(|d| d.sources.is_empty());
    check! {c, "widget sources and options are typed", mesh && rows && demo, wby}
    let clip = wby.get("fig-clip");
    check! {c, "pre-caption widget takes its float's label and figure number", clip.is_some_and(|w| w.label.as_deref() == Some("fig:clip") && w.figure.as_deref() == Some("2")), clip}
    check! {c, "widgets outside a float list no label or figure", UNFLOATED.split_whitespace().all(|id| wby.get(id).is_some_and(|w| w.label.is_none() && w.figure.is_none())), wby}

    // A sidecar that lost track of the pdf is an error, not a shorter list.
    let sidecar = out.with_extension("mfw");
    std::fs::write(
        &sidecar,
        format!("{text}widget|ghost|chart|chart@1|||house|p.png|spec=a.json|height=1pt|Ghost\n"),
    )
    .unwrap();
    let ws = list(cx, "main.tex");
    check! {c, "stale sidecar is an error naming the id", ws.as_ref().is_err_and(|e| e.contains("ghost") && e.contains("recompile")), ws}
    std::fs::remove_file(&sidecar).unwrap();
    let wm = list(cx, "main.tex");
    check! {c, "missing sidecar beside an annotated pdf is an error", wm.as_ref().is_err_and(|e| e.contains("in the pdf but not the sidecar")), wm}
    std::fs::write(&sidecar, &text).unwrap();

    let drawn = std::process::Command::new("mutool")
        .args(["draw", "-F", "txt", "-o", "-"])
        .arg(out.with_extension("pdf"))
        .output();
    check! {c, "mutool draws the pdf as text", drawn.as_ref().is_ok_and(|o| o.status.success()), drawn}
    let txt = drawn
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    check! {c, "no bundle url in the text", !txt.contains("example.org/papers/demo"), txt}
    check! {c, "no interactive mark in the text", !txt.contains("Interactive version"), txt}
    check! {c, "table keeps the header and two rows", txt.contains("alpha") && txt.contains("beta"), txt}
    check! {c, "table drops rows past pdfrows", !txt.contains("gamma") && !txt.contains("delta"), txt}
}

/// reader-flags.tex: the paper records the last value of each flag and the
/// head as written, and its bundle carries them.
fn reader_flags(c: &mut Vec<String>, cx: &Core, folder: &Path) {
    let paper = Paper::parse(&read(&out(cx, IP, "reader-flags.tex"), "mfw"), None);
    let want = (
        ReaderFlags {
            contents: Contents::Off,
            measure: Measure::Wide,
            pdf_link: PdfLink::End,
        },
        Meta {
            description: Some("Reader flags, checked. #1".into()),
            language: Some("de".into()),
            canonical: Some(r"https://example.org/flags/?q=1\%#top".into()),
        },
    );
    check! {c, "reader-flags: the paper records the last flags, the description as plain text and the head as written", paper.as_ref().is_ok_and(|p| (p.reader, p.meta.clone()) == want), paper}
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(folder.join("manifest.json")).unwrap_or_default())
            .unwrap_or_default();
    let page = std::fs::read_to_string(folder.join("index.html")).unwrap_or_default();
    let head = page.contains("<html lang=\"de\">")
        && page.contains("<meta name=\"description\" content=\"Reader flags, checked. #1\">")
        && page.contains("<link rel=\"canonical\" href=\"https://example.org/flags/?q=1%#top\">");
    let link = page.contains("<p class=\"m-pdf-link\"><a id=\"pdf-link\" href=\"paper.pdf\" download=\"paper.pdf\">Download PDF</a></p></article><footer class=\"m-colophon\">");
    check! {c, "reader-flags: the bundle carries the flags and the head", manifest["paper"]["reader"] == json!({"contents": "off", "measure": "wide", "pdfLink": "end"}) && head && link, (&manifest["paper"], page.get(..600))}
}

/// Export `<stem>.tex` in both profiles into `dir`; every converted widget
/// placeholder must join a widget record, every live equation fill in, and
/// the runtime warnings are WARNS'.
fn export(c: &mut Vec<String>, cx: &Core, stem: &str, dir: &Path) {
    let rel = format!("{stem}.tex");
    let count = list(cx, &rel)
        .map(|l| l.widgets.len())
        .unwrap_or(usize::MAX);
    std::fs::create_dir_all(dir).unwrap();
    for (profile, name, reader) in [
        (BundleProfile::Folder, "folder", "folder/index.html"),
        (BundleProfile::SingleFile, "single.html", "single.html"),
    ] {
        let r = export_to(cx, &rel, &dir.join(name), profile);
        let joined = r.as_ref().is_ok_and(|r| {
            !r.warnings.iter().any(|w| {
                matches!(
                    w.kind,
                    BundleWarningKind::WidgetJoin | BundleWarningKind::LiveEquation
                )
            })
        });
        let html = std::fs::read_to_string(dir.join(reader)).unwrap_or_default();
        let warns: Vec<&str> = r
            .iter()
            .flat_map(|r| &r.warnings)
            .filter(|w| w.kind == BundleWarningKind::Runtime)
            .map(|w| w.message.as_str())
            .collect();
        let want: Vec<&str> = table(WARNS).filter(|w| w.0 == stem).map(|w| w.1).collect();
        let warned =
            warns.len() == want.len() && warns.iter().zip(&want).all(|(g, w)| g.contains(w));
        check! {c, format!("{rel}: {name} gives the runtime warnings expected"), warned, warns}
        check! {c, format!("{rel}: {name} export succeeds"), r.is_ok(), r}
        if stem == "missing-poster" {
            let placeholders: Vec<&str> = r
                .iter()
                .flat_map(|r| &r.warnings)
                .filter(|w| w.kind == BundleWarningKind::PlaceholderPoster)
                .map(|w| w.message.as_str())
                .collect();
            let each = ["gone", "gone-rt", "no-still"].iter().all(|id| {
                placeholders.iter().any(|m| {
                    m.starts_with(&format!("widget {id} exports with a placeholder poster"))
                })
            });
            check! {c, format!("{rel}: {name} warns of each placeholder poster"), each, placeholders}
        }
        check! {c, format!("{rel}: {name} converted placeholders and live equations join their records"), joined && html.contains("<article class=\"ltx_document\">") && html.matches("data-widget=").count() == count, r}
        // The anchors a host's build edits around: the policy first in head,
        // one title, and body opening on the one main.
        let page = html
            .split("<script type=\"application/json\"")
            .next()
            .unwrap_or("");
        let anchors = html.contains("<head><meta http-equiv=\"Content-Security-Policy\"")
            && page.matches("<title>").count() == 1
            && page.matches("<main").count() == 1
            && page
                .split_once("<body")
                .and_then(|(_, b)| b.split_once('>'))
                .is_some_and(|(_, b)| b.starts_with("<main>"));
        check! {c, format!("{rel}: {name} keeps the host's anchors"), anchors, page.get(..400)}
    }
}

/// The playground paper (e2e/fixtures/playground): it compiles clean with
/// its bibliography, its sidecar, pdf and widget list say what the paper
/// does, and its single-file export goes to `dir` for article-run.mjs and
/// article-frame-run.mjs.
fn playground(c: &mut Vec<String>, cx: &Core, root: &Path, dir: &Path) {
    walk(&repo().join("e2e/fixtures/playground"), Some(root));
    std::fs::copy(sty(), root.join("maleficium-interactive.sty")).unwrap();
    let before = walk(root, None);
    maleficium_core::grant_root(cx, "pg", &root.to_string_lossy()).unwrap();
    let (r, text) = compile(cx, "pg", "main.tex");
    check! {c, "playground compiles", r.failure.is_none() && r.pdf_path.is_some(), text}
    let out = out(cx, "pg", "main.tex");
    let log = read(&out, "log");
    let undefined = regex::Regex::new(r"(Reference|Citation).*undefined|(?m)^! ").unwrap();
    check! {c, "playground: no undefined references and no TeX errors", !undefined.is_match(&log), log}

    let sidecar = read(&out, "mfw");
    let pdf = std::fs::read(out.with_extension("pdf")).unwrap_or_default();
    let parsed = Paper::parse(&sidecar, Some(pdf));
    check! {c, "playground: the sidecar and the pdf parse as one paper", parsed.is_ok(), parsed}
    let (widgets, equations) = parsed.map(|p| (p.widgets, p.equations)).unwrap_or_default();
    let ids: Vec<&str> = PG.lines().filter_map(|l| l.split(' ').next()).collect();
    let mut got: Vec<&str> = widgets.iter().map(|w| w.id.as_str()).collect();
    got.sort();
    let mut want = ids.clone();
    want.sort();
    check! {c, "playground: the paper holds every widget, each with alt text", got == want && widgets.iter().all(|w| !w.alt.trim().is_empty()), widgets}
    let leqs: Vec<&str> = equations.iter().map(|e| e.id.as_str()).collect();
    let (eqs, docs) = PG_SIDECAR.split_once('\n').unwrap();
    check! {c, "playground: the sidecar records the live equations", leqs.join(" ") == eqs.trim_start_matches("liveeq: "), leqs}
    check! {c, "playground: the sidecar records the document params, their binds and the equations using them", lines_of(&sidecar, &["docparam", "bind", "docref"]).join("\n") == docs, sidecar}

    let (named, links) = annotations(&out.with_extension("pdf"));
    let mut marks: Vec<&str> = named.iter().map(|n| n.0.as_str()).collect();
    marks.sort();
    check! {c, "playground: the pdf carries one annotation per widget and no text links", marks == want && !links, marks}

    let wl = widgets::listed(cx, "pg", path("main.tex"))
        .map(|l| l.widgets)
        .unwrap_or_default();
    let types: std::collections::BTreeSet<&str> = wl.iter().map(|w| w.kind.name()).collect();
    let mut listed: Vec<&str> = wl.iter().map(|w| w.id.as_str()).collect();
    listed.sort();
    check! {c, "playground: the widget list holds every widget and no other", listed == want, listed}
    let paper = widgets::read(cx, "pg", path("main.tex")).ok();
    let d =
        maleficium_core::structure::diagnostics(cx, "pg", path("main.tex"), 500, paper.as_ref())
            .map(|d| json!(d.diagnostics));
    check! {c, "playground: diagnostics report nothing the export would refuse", d.as_ref().is_ok_and(|d| !d.to_string().contains(r#""severity":"error""#)), d}
    check! {c, "playground: the widget list covers all six types", types.into_iter().eq(["chart", "custom", "model", "plotly", "table", "video"]), wl}
    check! {c, "playground: the widget list follows the pdf, page by page, with well-formed rects", wl.is_sorted_by_key(|w| w.page) && wl.iter().all(|w| w.page >= 1 && w.rect.x0 < w.rect.x1 && w.rect.y0 < w.rect.y1), wl}
    let by: HashMap<&str, serde_json::Value> = wl
        .iter()
        .map(|w| (w.id.as_str(), serde_json::to_value(w).unwrap()))
        .collect();
    let extra: HashMap<String, serde_json::Value> = serde_json::from_str(PG_LIST).unwrap();
    for l in PG.lines() {
        let [id, kind, runtime, label] = l.split(' ').collect::<Vec<_>>()[..] else {
            panic!("{l}");
        };
        // A widget with no label records no figure.
        let given = |v: &'static str| (v != "-").then_some(v);
        let row = widgets.iter().find(|w| w.id == id);
        let recorded = row.is_some_and(|w| {
            w.kind.name() == kind
                && w.runtime.as_deref() == given(runtime)
                && w.label.as_deref() == given(label)
                && (label != "-" || w.figure.is_none())
        });
        check! {c, format!("playground: {id} in the paper has its type, runtime, label and figure"), recorded, row}
        let runtime = (runtime != "-").then_some(runtime);
        let mut want = json!({"type": kind, "runtime": runtime});
        want.as_object_mut().unwrap().extend(
            extra
                .get(id)
                .and_then(|e| e.as_object())
                .cloned()
                .unwrap_or_default(),
        );
        let w = by.get(id).cloned().unwrap_or_default();
        let bad: Vec<&String> = want
            .as_object()
            .unwrap()
            .iter()
            .filter(|(k, v)| match k.as_str() {
                "options" => v.as_object().unwrap().iter().any(|(ok, ov)| {
                    !w["options"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|o| o["key"] == ok.as_str() && (ov == "*" || o["value"] == *ov))
                }),
                _ => w[k.as_str()] != **v,
            })
            .map(|(k, _)| k)
            .collect();
        check! {c, format!("playground: {id} is listed as the paper says"), bad.is_empty(), (bad, w)}
    }
    let fig = |id: &str| by.get(id).map(|w| w["figure"].is_string());
    let captioned = [
        "fig-model",
        "fig-video",
        "fig-chart",
        "fig-plotly-tradeoff",
        "fig-plotly-latency",
        "fig-html",
    ];
    check! {c, "playground: captioned widgets carry a figure number", captioned.iter().all(|id| fig(id) == Some(true)), ""}
    let declaring: Vec<String> = Reader(cx)
        .status("pg", path("main.tex"))
        .map(|s| s.runtimes)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|s| match s {
            WidgetApprovalStatus::Approved(a) => {
                (a.declared_origins != Default::default()).then_some(a.widget)
            }
            WidgetApprovalStatus::ApprovalRequired(r) => {
                (r.declared_origins != Default::default()).then_some(r.widget)
            }
        })
        .collect();
    check! {c, "playground: origins stay with the html folders that declare them", declaring.len() == 2, declaring}
    let camera = by.get("fig-model-pose").and_then(|w| {
        w["options"]
            .as_array()?
            .iter()
            .find(|o| o["key"] == "camera")?["value"]
            .as_str()
            .map(|v| v.split(' ').count())
    });
    check! {c, "playground: the posed model's camera is a 4x4 matrix", camera == Some(16), camera}
    let rect = |id: &str| {
        wl.iter()
            .find(|w| w.id == id)
            .map(|w| (w.page, w.rect.x0, w.rect.x1))
    };
    let side = matches!((rect("fig-pair-a"), rect("fig-pair-b")), (Some((p, a0, a1)), Some((q, b0, b1))) if p == q && (a1 <= b0 || b1 <= a0));
    check! {c, "playground: subfigure widgets sit side by side", side, (rect("fig-pair-a"), rect("fig-pair-b"))}

    let txt = std::process::Command::new("mutool")
        .args(["draw", "-F", "txt", "-o", "-"])
        .arg(out.with_extension("pdf"))
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    let printed = [
        "theory of communication",
        "[1]",
        "ours-base",
        "First panel",
        "Second panel",
        "Left panel",
        "Right panel",
    ];
    let absent = [
        "ours-large",
        "example.org/papers/playground",
        "Interactive version",
    ];
    check! {c, "playground: the pdf text has its bibliography, pdfrows rows and subfigure captions, and no bundle url or mark", printed.iter().all(|t| txt.to_lowercase().contains(&t.to_lowercase())) && !absent.iter().any(|t| txt.contains(t)), txt}

    std::fs::create_dir_all(dir).unwrap();
    let single = dir.join("single.html");
    let e = bundle::export_bundle(
        cx,
        "pg",
        path("main.tex"),
        &single.to_string_lossy(),
        BundleProfile::SingleFile,
    );
    check! {c, "playground: the single-file export", e.is_ok() && single.is_file(), e}
    let figures: Vec<_> = e
        .iter()
        .flat_map(|e| &e.warnings)
        .filter(|w| w.kind == BundleWarningKind::Figure)
        .collect();
    check! {c, "playground: every figure resolves, one through the \\graphicspath of an \\input file", figures.is_empty(), figures}
    let poster_cache = root.join(".maleficium");
    let mut after = walk(root, None);
    after.retain(|p, _| !p.starts_with(&poster_cache));
    check! {c, "playground: no project writes apart from the poster cache", after == before, after.keys()}
}

#[derive(Deserialize)]
struct Vectors {
    values: Vec<Value>,
    rejects: Vec<Reject>,
}

#[derive(Deserialize)]
struct Value {
    expr: String,
    vars: BTreeMap<String, serde_json::Number>,
    places: u32,
    out: Option<String>,
}

#[derive(Deserialize)]
struct Reject {
    expr: String,
    names: Vec<String>,
    tex: bool,
}

/// Every shared case of `expr.vectors.json` through the
/// package's l3fp path in one compile. Each value must show the expected
/// text (empty when undefined), each reject marked tex be refused.
fn vectors(c: &mut Vec<String>, cx: &Core, dir: &Path) {
    let v: Vectors = serde_json::from_slice(
        &std::fs::read(repo().join("embed-runtime/src/expr.vectors.json")).unwrap(),
    )
    .unwrap();
    // One line per case, V;expr;names;k=v,...;places or R;expr;names, with
    // the value's expected text, or None for a refusal.
    let mut cases: Vec<(String, Option<&str>)> = v
        .values
        .iter()
        .map(|x| {
            let names: Vec<&str> = x.vars.keys().map(String::as_str).collect();
            let vars: Vec<String> = x.vars.iter().map(|(k, n)| format!("{k}={n}")).collect();
            (
                format!(
                    "V;{};{};{};{}",
                    x.expr,
                    names.join(","),
                    vars.join(","),
                    x.places
                ),
                Some(x.out.as_deref().unwrap_or("")),
            )
        })
        .collect();
    cases.extend(
        v.rejects
            .iter()
            .filter(|r| r.tex)
            .map(|r| (format!("R;{};{}", r.expr, r.names.join(",")), None)),
    );
    check! {c, "every case is one line of at most five fields", cases.iter().all(|(l, _)| !l.contains('\n') && l.matches(';').count() <= 4), cases}

    walk(&repo().join("e2e/fixtures/expr-vectors"), Some(dir));
    std::fs::copy(sty(), dir.join("maleficium-interactive.sty")).unwrap();
    std::fs::write(
        dir.join("cases.txt"),
        cases
            .iter()
            .map(|x| format!("{}\n", x.0))
            .collect::<String>(),
    )
    .unwrap();
    maleficium_core::grant_root(cx, "lv", &dir.to_string_lossy()).unwrap();
    let (r, text) = compile(cx, "lv", "main.tex");
    check! {c, "the vector driver compiles", r.failure.is_none(), text}
    let log = read(&out(cx, "lv", "main.tex"), "log");
    let re = regex::Regex::new(r"(?m)^LEQ\|(\d+)\|(OUT|ERR)\|(.*)\|$").unwrap();
    let got: HashMap<usize, (&str, &str)> = re
        .captures_iter(&log)
        .map(|m| {
            let (_, [n, kind, text]) = m.extract();
            (n.parse().unwrap(), (kind, text))
        })
        .collect();
    let bad: Vec<String> = cases
        .iter()
        .enumerate()
        .filter_map(|(i, (line, want))| {
            let g = got.get(&(i + 1));
            let ok = match want {
                Some(out) => g == Some(&("OUT", *out)),
                None => g.is_some_and(|(kind, text)| *kind == "ERR" && !text.is_empty()),
            };
            (!ok).then(|| format!("{line}: want {want:?} (None: a refusal), got {g:?}"))
        })
        .collect();
    check! {c, format!("all {} cases agree with l3fp", cases.len()), bad.is_empty(), bad}
}
