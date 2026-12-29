//! The fixture papers of `e2e/fixtures/interactive/` through the real engine:
//! every paper compiles or fails naming its cause, the sidecar and the widget
//! list read as the papers say, and the exportable papers export in both
//! profiles into `target/papers-bundles/` with each converted widget
//! placeholder joined to its record. Every built-in template compiles, and a
//! paper's own packages and an undefined macro leave it an article.
//! `make test-papers` runs it with `MFW_ENGINE` set.

use mfw_papers::bundle::{
    BundleDest, BundleExported, BundleProfile, BundleWarningKind, Export, PageFor, article_view,
};
use mfw_papers::package::create_project;
use mfw_papers::widgets::{self, Contents, Measure, Meta, Paper, PdfLink, ReaderFlags, Widget};
use mfw_project::dirs::env_path;
use mfw_project::engine::EngineCfg;
use mfw_project::outputs::{out_dir_for, outputs_of};
use mfw_project::proc::CancelToken;
use mfw_project::{Dirs, RootId};
use mfw_service::api::Response;
use mfw_service::compile::{JobOutcome, JobRecord};
use mfw_service::{ClientKind, CompileOutcome, Service, ServiceConfig};

use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{Array, Dict};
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

const FAILS: &str = r"bad-duplicate.tex: Duplicate widget id
bad-id.tex: must match [a-z0-9]
bad-option.tex: `zoom' undefined in families
bad-interactive-bar.tex: character `|' is not allowed
bad-interactive-repeat.tex: options= gives `sheet' twice
bad-interactive-novalue.tex: option `wide' needs a value: write wide=...
bad-contents.tex: Contents flag `sideways' must be left, margin, top, inline or off
bad-measure.tex: Measure flag `huge' must be narrow, default, wide or full
bad-style.tex: Reader style `my|style.css' is not the path of a .css file";

/// The papers that export, by stem.
const EXPORTS: &str = "main plain reader-flags missing-poster folders";

/// missing-poster.tex's widgets with no poster to show: the file and line
/// each one's macro ends on, and what its warning says.
const PLACEHOLDERS: [(&str, u32, &str); 3] = [
    (
        "missing-poster.tex",
        19,
        "widget webp-still shows a placeholder: poster= figures/still.webp: not a PDF, PNG or JPEG",
    ),
    (
        "missing-poster.tex",
        21,
        "widget gone shows a placeholder: poster= figures/gone.png: file not found",
    ),
    (
        "parts/no-still.tex",
        2,
        "widget no-still shows a placeholder: it has no poster=",
    ),
];

/// lost-folder.tex's widgets, which compile and cannot run: the line each
/// one's macro ends on, and what its error says.
const LOST: [(u32, &str); 4] = [
    (4, "widget missing: there is no widgets/missing/index.html"),
    (5, "widget no-page: there is no figures/index.html"),
    (
        7,
        "widget root: a widget needs a folder with a name of its own: put its page in one",
    ),
    (8, "widget outside: there is no ../outside/index.html"),
];

/// Sidecar lines papers must write exactly: a paper, then its lines of those kinds.
const EXACT: &str = r#"folders.tex
widget|one|widgets/shared sheet/|||figures/demo.png|height=170.71652pt,options=label=plain|The plain sheet
widget|two|widgets/shared sheet|||figures/demo.png|height=170.71652pt,options=label=a%20%26%20b%23%2050%25%2Bc_d&note=x%20%23%20y%2C%20%245%20%22Ours%22%7E%C3%A9|The "marked" sheet, 20°C…
widget|fixed|widgets/fixed/||||height=142.26378pt|A fixed panel
widget|tall|widgets/tall/||||height=142.26378pt|A tall page"#;

/// The playground paper's widgets in document order: `<id> <folder> <label>`,
/// `-` for no label.
const PG: &str = "fig-html widgets/demo fig:html
fig-bridge widgets/bridge fig:bridge
fig-wave widgets/wave fig:wave
fig-pair-a widgets/bridge fig:pair-a
fig-pair-b widgets/bridge fig:pair-b
demo-bare widgets/demo -
demo-inline widgets/demo -
fig-chart widgets/chart fig:chart
fig-plotly widgets/plotly fig:plotly
fig-model widgets/model fig:model
fig-table widgets/table fig:table
fig-video widgets/video fig:video
fig-youtube widgets/youtube fig:youtube";

const MAIN_IDS: &str = "fig-above fig-below fig-no-alt fig-demo";
const UNFLOATED: &str = "fig-no-alt fig-demo";

fn table(t: &'static str) -> impl Iterator<Item = (&'static str, &'static str)> {
    t.lines().map(|l| l.split_once(": ").unwrap())
}

fn path(rel: &str) -> &Utf8UnixPath {
    Utf8UnixPath::new(rel)
}

/// `rel`'s compile outputs, extension left off: `<outdir>/<stem>`.
fn out(cx: &Service, id: RootId, rel: &str) -> PathBuf {
    let o = outputs_of(&cx.project(id).unwrap(), path(rel)).unwrap();
    o.outdir.join(o.main_file.trim_end_matches(".tex"))
}

fn read(p: &Path, ext: &str) -> String {
    std::fs::read_to_string(p.with_extension(ext)).unwrap_or_default()
}

/// Compile `rel`: the outcome, and every line the compile printed.
fn compile(cx: &Service, id: RootId, rel: &str) -> (CompileOutcome, String) {
    let client = cx.attach(ClientKind::Cli, "papers");
    let call = |req| {
        let req = serde_json::from_value(req).unwrap();
        client.call(req).unwrap_or_else(|e| panic!("{rel}: {e}"))
    };
    let start = json!({"op": "compileStart", "params": {"rootId": id, "mainRel": rel}});
    let Response::CompileStart(started) = call(start) else {
        panic!("{rel}: no job started")
    };
    let poll = json!({"op": "jobPoll", "params": {"job": started.job, "waitMs": 60_000}});
    let (r, lines) = loop {
        match call(poll.clone()) {
            Response::JobPoll(JobRecord {
                outcome: Some(JobOutcome::Compile(outcome)),
                lines,
                ..
            }) => break (outcome, lines),
            Response::JobPoll(JobRecord { outcome: None, .. }) => {}
            other => panic!("{rel}: not a compile: {other:?}"),
        }
    };
    let mut text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    text.push_str(&r.message);
    (r, text)
}

fn list(cx: &Service, id: RootId, rel: &str) -> Result<Vec<Widget>, String> {
    widgets::read(&cx.project(id)?, path(rel)).map(|p| p.widgets)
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

/// Whether any annotation of a pdf is a uri link.
fn has_links(pdf: &Path) -> bool {
    let pdf = Pdf::new(std::fs::read(pdf).unwrap()).unwrap();
    pdf.pages().iter().any(|page| {
        page.raw()
            .get::<Array>("Annots")
            .iter()
            .flat_map(|a| a.iter::<Dict>())
            .any(|a| a.get::<Dict>("A").is_some_and(|d| d.contains_key("URI")))
    })
}

/// A pdf's text, as mutool draws it.
fn pdf_text(pdf: &Path) -> String {
    let drawn = std::process::Command::new("mutool")
        .args(["draw", "-F", "txt", "-o", "-"])
        .arg(pdf)
        .output()
        .unwrap();
    assert!(drawn.status.success(), "{drawn:?}");
    String::from_utf8_lossy(&drawn.stdout).into_owned()
}

/// Whether a widget's typeset box and line have a size.
fn sized(w: &Widget) -> bool {
    w.width > 0.0 && w.height > 0.0 && w.line_width > 0.0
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
    let roots = ["proj", "playground", "own", "templates"].map(|d| scratch.join(d));
    for d in [&scratch, &bundles] {
        if d.exists() {
            std::fs::remove_dir_all(d).unwrap();
        }
    }
    let roots = roots.map(|d| {
        std::fs::create_dir_all(&d).unwrap();
        dunce::canonicalize(d).unwrap()
    });
    let data = scratch.join("data");
    let cache = env_path("MFW_CACHE_DIR").unwrap_or_else(|| data.join("cache"));
    let cx = Service::new(ServiceConfig {
        dirs: Dirs::new(&data, &cache),
        engine: EngineCfg::from_env(dirs::data_local_dir()),
        private: Some("it is a test's".to_owned()),
        log: mfw_service::log::LogSink::Memory,
    });
    // The cache may be shared: a run never reads an earlier run's outputs.
    for r in &roots {
        let o = out_dir_for(cx.dirs().cache(), r);
        if o.exists() {
            std::fs::remove_dir_all(o).unwrap();
        }
    }
    let mut c = Vec::new();
    interactive(&mut c, &cx, &roots[0], &bundles);
    playground(&mut c, &cx, &roots[1], &bundles.join("playground"));
    own_packages(&mut c, &cx, &roots[2]);
    every_template(&mut c, &cx, &roots[3]);
    assert!(c.is_empty(), "{} checks failed:\n{}", c.len(), c.join("\n"));
}

/// The fixture papers compiled, listed and checked, then exported.
fn interactive(c: &mut Vec<String>, cx: &Service, root: &Path, bundles: &Path) {
    let fixture = repo().join("e2e/fixtures/interactive");
    walk(&fixture, Some(root));
    // A project holds its own package: copy the canonical file in, as a template does.
    std::fs::copy(sty(), root.join("maleficium-interactive.sty")).unwrap();
    // plain.tex shows a figure from beside the project, and reader-flags.tex
    // names a stylesheet there.
    let shared = root.with_file_name("shared");
    std::fs::create_dir_all(&shared).unwrap();
    std::fs::copy(root.join("figures/demo.png"), shared.join("still.png")).unwrap();
    std::fs::write(shared.join("thème sombre.css"), "main{--from-style:1}").unwrap();
    let before = walk(root, None);
    let id = cx.open(&root.to_string_lossy()).unwrap().id();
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
        .map(|f| f.0.to_string())
        .chain(["lost-folder.tex".to_string()])
        .chain(exports)
        .collect();
    papers.sort();
    expected.sort();
    check! {c, "every fixture paper has an expectation", papers == expected, papers}

    let wn = list(cx, id, "bad-id.tex");
    check! {c, "widget list before any compile is an error", wn.as_ref().is_err_and(|e| e.contains("compile it first")), wn}
    let early = root.with_file_name("early");
    let e = export_to(cx, id, "main.tex", &early, BundleProfile::Folder);
    check! {c, "export before any compile is refused and writes nothing", e.as_ref().is_err_and(|e| e.contains("compile it first")) && !early.exists(), e}

    let compiled: HashMap<&str, (CompileOutcome, String)> = expected
        .iter()
        .map(|rel| (rel.as_str(), compile(cx, id, rel)))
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
        let got = read(&out(cx, id, rel), "mfw");
        check! {c, format!("{rel} sidecar lines are exact"), lines_of(&got, &kinds) == want, got}
    }
    main_paper(c, cx, id);

    // Each widget with no poster to show is a placeholder in the pdf and one
    // warning on its line of the source; the compile goes on.
    let (r, _) = &compiled["missing-poster.tex"];
    let said: Vec<(&str, u32, &str)> = r
        .diagnostics
        .iter()
        .map(|d| {
            let file = d.path.as_ref().map_or("", |p| p.as_str());
            (file, d.line, d.message.as_str())
        })
        .collect();
    check! {c, "each placeholder warns once on its widget's line", said == PLACEHOLDERS, r.diagnostics}
    let boxes = pdf_text(&out(cx, id, "missing-poster.tex").with_extension("pdf"))
        .matches("Interactive figure")
        .count();
    check! {c, "the pdf draws a placeholder for each", boxes == PLACEHOLDERS.len(), boxes}

    let (r, _) = &compiled["lost-folder.tex"];
    let said: Vec<(u32, &str)> = r
        .diagnostics
        .iter()
        .filter(|d| !d.message.contains("placeholder"))
        .map(|d| (d.line, d.message.as_str()))
        .collect();
    check! {c, "each folder without a page is one error on its widget's line", said == LOST, r.diagnostics}

    let wp = list(cx, id, "plain.tex");
    check! {c, "package-free document lists no widgets", wp.as_ref().is_ok_and(|l| l.is_empty()), wp}

    for stem in EXPORTS.split_whitespace() {
        export(c, cx, id, stem, &bundles.join(stem));
    }
    let page = std::fs::read_to_string(bundles.join("main/folder/index.html")).unwrap_or_default();
    let alt = page
        .split_once("<figure id=\"fig-no-alt\"")
        .and_then(|(_, f)| f.split_once("</figure>"))
        .is_some_and(|(f, _)| f.contains(" alt=\"\">"));
    check! {c, "main: a widget without alt= has an empty img alt", alt, ""}
    reader_flags(c, cx, id, &bundles.join("reader-flags/folder"));

    // SOURCE_DATE_EPOCH (make test-papers sets it): a second compile and
    // export of main.tex is byte-identical to the first.
    let (r, _) = compile(cx, id, "main.tex");
    let again = root.with_file_name("again");
    std::fs::create_dir_all(&again).unwrap();
    let e = [
        (BundleProfile::Folder, "folder"),
        (BundleProfile::SingleFile, "single.html"),
    ]
    .map(|(p, name)| export_to(cx, id, "main.tex", &again.join(name), p));
    let first = walk(&bundles.join("main"), None).into_values();
    let same = e.iter().all(Result::is_ok) && first.eq(walk(&again, None).into_values());
    check! {c, "a second compile and export of main.tex is byte-identical", r.failure.is_none() && same, e}
    check! {c, "porcelain shows no project writes", walk(root, None) == before, ""}
}

/// Export `rel` to `dest` in `profile`.
fn export_to(
    cx: &Service,
    id: RootId,
    rel: &str,
    dest: &Path,
    profile: BundleProfile,
) -> Result<BundleExported, String> {
    let export = Export::Bundle(bundle_dest(dest, profile));
    let cancel = CancelToken::default();
    let (exported, _) = export.run(
        &cx.project(id)?,
        cx.engine(),
        path(rel),
        &cancel,
        &mut |_| {},
    )?;
    Ok(exported)
}

/// `path` as a destination an export may write over.
fn bundle_dest(path: &Path, profile: BundleProfile) -> BundleDest {
    BundleDest {
        path: path.to_string_lossy().into_owned(),
        profile,
        overwrite: true,
    }
}

/// main.tex: its sidecar, its pdf text and its widget list.
fn main_paper(c: &mut Vec<String>, cx: &Service, id: RootId) {
    let out = out(cx, id, "main.tex");
    let text = read(&out, "mfw");
    let paper = Paper::parse(&text);
    check! {c, "the sidecar parses", paper.is_ok(), paper}
    let records = paper.map(|p| p.widgets).unwrap_or_default();
    let by_id: HashMap<&str, &Widget> = records.iter().map(|w| (w.id.as_str(), w)).collect();
    check! {c, "the paper's widgets are the document's, in document order", records.iter().map(|w| w.id.as_str()).eq(MAIN_IDS.split_whitespace()), records}
    check! {c, "the paper's alts are as given, fig-no-alt's empty", records.iter().all(|w| w.alt.is_empty() == (w.id == "fig-no-alt")), records}
    let log = read(&out, "log");
    check! {c, "a widget without alt= warns", log.contains("widget fig-no-alt has no alt="), ""}
    let float = |id: &str| {
        by_id
            .get(id)
            .map(|w| (w.label.as_deref(), w.figure.as_deref()))
    };
    check! {c, "post-caption float captures label and figure", float("fig-above") == Some((Some("fig:above"), Some("1"))), float("fig-above")}
    check! {c, "pre-caption float fills its label and figure", float("fig-below") == Some((Some("fig:below"), Some("2"))), float("fig-below")}
    check! {c, "widgets outside a captioned float record no label or figure", UNFLOATED.split_whitespace().all(|id| float(id) == Some((None, None))), text}

    let pdf = out.with_extension("pdf");
    check! {c, "the pdf carries no text links", !has_links(&pdf), ""}

    let w = list(cx, id, "main.tex");
    check! {c, "widget list shows the compiled fixture", w.is_ok(), w}
    let wl = w.unwrap_or_default();
    check! {c, "widget list returns every widget in document order", wl.iter().map(|x| x.id.as_str()).eq(MAIN_IDS.split_whitespace()), wl}
    let agrees = |x: &Widget| {
        let folder = |w: &Widget| w.folder.trim_end_matches('/').to_string();
        by_id
            .get(x.id.as_str())
            .is_some_and(|w| folder(x) == folder(w))
    };
    check! {c, "widget list agrees with the paper on its folders", wl.iter().all(agrees), wl}
    check! {c, "every widget has its box's size and its line's", wl.iter().all(sized), wl}
    let wby: HashMap<&str, &Widget> = wl.iter().map(|x| (x.id.as_str(), x)).collect();
    let below = wby.get("fig-below");
    check! {c, "pre-caption widget takes its float's label and figure number", below.is_some_and(|w| w.label.as_deref() == Some("fig:below") && w.figure.as_deref() == Some("2")), below}
    check! {c, "widgets outside a float list no label or figure", UNFLOATED.split_whitespace().all(|id| wby.get(id).is_some_and(|w| w.label.is_none() && w.figure.is_none())), wby}

    let txt = pdf_text(&pdf);
    check! {c, "no bundle url in the text", !txt.contains("example.org/papers/demo"), txt}
    check! {c, "no interactive mark in the text", !txt.contains("Interactive version"), txt}
}

/// reader-flags.tex: the paper records the last value of each flag and the
/// head as written, and its bundle carries them.
fn reader_flags(c: &mut Vec<String>, cx: &Service, id: RootId, folder: &Path) {
    let paper = Paper::parse(&read(&out(cx, id, "reader-flags.tex"), "mfw"));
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
    let page = std::fs::read_to_string(folder.join("index.html")).unwrap_or_default();
    let head = page.contains("<html lang=\"de\">")
        && page.contains("<meta name=\"description\" content=\"Reader flags, checked. #1\">")
        && page.contains("<link rel=\"canonical\" href=\"https://example.org/flags/?q=1%#top\">");
    let link = page.contains("<p class=\"m-pdf-link\"><a id=\"pdf-link\" href=\"paper.pdf\" download=\"paper.pdf\">Download PDF</a></p></article><footer class=\"m-colophon\">");
    let body =
        page.contains("<body class=\"m-reader\" data-contents=\"off\" data-measure=\"wide\">");
    check! {c, "reader-flags: the bundle carries the flags and the head", body && head && link, page.get(..600)}
    check! {c, "reader-flags: the bundle carries the stylesheet", page.contains("--from-style:1"), ""}
}

/// Export `<stem>.tex` in both profiles into `dir`; every converted widget
/// placeholder must join a widget record.
fn export(c: &mut Vec<String>, cx: &Service, id: RootId, stem: &str, dir: &Path) {
    let rel = format!("{stem}.tex");
    let count = list(cx, id, &rel).map(|l| l.len()).unwrap_or(usize::MAX);
    std::fs::create_dir_all(dir).unwrap();
    for (profile, name, reader) in [
        (BundleProfile::Folder, "folder", "folder/index.html"),
        (BundleProfile::SingleFile, "single.html", "single.html"),
    ] {
        let r = export_to(cx, id, &rel, &dir.join(name), profile);
        let joined = r.as_ref().is_ok_and(|r| {
            !r.warnings
                .iter()
                .any(|w| w.kind == BundleWarningKind::WidgetJoin)
        });
        let html = std::fs::read_to_string(dir.join(reader)).unwrap_or_default();
        check! {c, format!("{rel}: {name} export succeeds"), r.is_ok(), r}
        if stem == "plain" {
            let quiet = r.as_ref().is_ok_and(|r| {
                r.warnings
                    .iter()
                    .all(|w| w.kind != BundleWarningKind::Figure)
            });
            check! {c, format!("{rel}: {name} shows the figure from outside the project"), quiet && html.contains("<img src="), r}
        }
        if stem == "missing-poster" {
            let said: Vec<(BundleWarningKind, &str)> = r
                .iter()
                .flat_map(|r| &r.warnings)
                .map(|w| (w.kind, w.message.as_str()))
                .collect();
            let want = PLACEHOLDERS.map(|p| (BundleWarningKind::PlaceholderPoster, p.2));
            check! {c, format!("{rel}: {name} warns of each placeholder and nothing else"), said == want, said}
            // A poster is a figure of the page: the PDF one as a PNG.
            let src = match profile {
                BundleProfile::Folder => "figures/",
                _ => "data:image/png;base64,",
            };
            let shown = ["A PDF still", "A PNG still"].iter().all(|alt| {
                html.split("<img class=\"poster\" src=\"").any(|p| {
                    p.starts_with(src)
                        && p.split_once('"')
                            .is_some_and(|(_, r)| r.starts_with(&format!(" alt=\"{alt}\"")))
                })
            });
            let boxes = ["A WebP still", "A missing still", "No still"].iter().all(|alt| {
                html.contains(&format!("<div class=\"poster m-no-poster\" role=\"img\" aria-label=\"{alt}\">Interactive figure</div>"))
            });
            check! {c, format!("{rel}: {name} shows the PDF and PNG posters and a named box for the rest"), shown && boxes, ""}
        }
        check! {c, format!("{rel}: {name} converted placeholders join their records"), joined && html.contains("<article class=\"ltx_document") && html.matches("data-widget=").count() == count, r}
        // The anchors a host's build edits around: one title, and body
        // opening on the one main.
        let page = html
            .split("<script type=\"application/json\"")
            .next()
            .unwrap_or("");
        let anchors = page.matches("<title>").count() == 1
            && page.matches("<main").count() == 1
            && page
                .split_once("<body")
                .and_then(|(_, b)| b.split_once('>'))
                .is_some_and(|(_, b)| b.starts_with("<main>"));
        check! {c, format!("{rel}: {name} keeps the host's anchors"), anchors, page.get(..400)}
    }
}

/// The playground paper (e2e/fixtures/playground, with the folders of
/// examples/widgets beside its own): it compiles clean with
/// its bibliography, its sidecar, pdf and widget list say what the paper
/// does, and its single-file export goes to `dir` for
/// article-run.mjs and article-frame-run.mjs.
fn playground(c: &mut Vec<String>, cx: &Service, root: &Path, dir: &Path) {
    walk(&repo().join("e2e/fixtures/playground"), Some(root));
    walk(
        &repo().join("examples/widgets"),
        Some(&root.join("widgets")),
    );
    std::fs::copy(sty(), root.join("maleficium-interactive.sty")).unwrap();
    let before = walk(root, None);
    let id = cx.open(&root.to_string_lossy()).unwrap().id();
    let (r, text) = compile(cx, id, "main.tex");
    check! {c, "playground compiles", r.failure.is_none() && r.pdf_path.is_some(), text}
    let out = out(cx, id, "main.tex");
    let log = read(&out, "log");
    let undefined = regex::Regex::new(r"(Reference|Citation).*undefined|(?m)^! ").unwrap();
    check! {c, "playground: no undefined references and no TeX errors", !undefined.is_match(&log), log}

    let sidecar = read(&out, "mfw");
    let parsed = Paper::parse(&sidecar);
    check! {c, "playground: the sidecar parses", parsed.is_ok(), parsed}
    let widgets = parsed.map(|p| p.widgets).unwrap_or_default();
    let says = |ws: &[Widget]| {
        ws.iter()
            .map(|w| {
                let label = w.label.as_deref().unwrap_or("-");
                let folder = w.folder.trim_end_matches('/');
                format!("{} {folder} {label}", w.id)
            })
            .eq(PG.lines())
    };
    check! {c, "playground: the paper holds every widget with its folder and label", says(&widgets), widgets}
    let wl = widgets::read(&cx.project(id).unwrap(), path("main.tex"))
        .map(|p| p.widgets)
        .unwrap_or_default();
    check! {c, "playground: a widget has a figure number when it has a label", widgets.iter().chain(&wl).all(|w| w.figure.is_some() == w.label.is_some()), widgets}
    check! {c, "playground: every widget has alt text", widgets.iter().all(|w| !w.alt.trim().is_empty()), widgets}

    let pdf = out.with_extension("pdf");
    check! {c, "playground: the pdf carries no text links", !has_links(&pdf), ""}

    check! {c, "playground: the widget list says the same", says(&wl), wl}
    let d = json!(r.diagnostics);
    check! {c, "playground: diagnostics report nothing the export would refuse", !d.to_string().contains(r#""severity":"error""#), d}
    check! {c, "playground: every widget has its box's size and its line's", wl.iter().all(sized), wl}
    let wave = wl.iter().find(|w| w.id == "fig-wave");
    check! {c, "playground: a widget's own width is recorded", wave.is_some_and(|w| w.options.iter().any(|o| o.key == "width") && w.width < w.line_width), wave}
    let half = |id: &str| wl.iter().find(|w| w.id == id).map(|w| w.line_width);
    let (a, full) = (half("fig-pair-a"), half("fig-html"));
    check! {c, "playground: a subfigure widget records its own line", a.is_some() && a == half("fig-pair-b") && a < full, (a, full)}

    let txt = pdf_text(&pdf);
    let printed = [
        "theory of communication",
        "[1]",
        "First panel",
        "Second panel",
        "Left panel",
        "Right panel",
    ];
    let absent = ["example.org/papers/playground", "Interactive version"];
    check! {c, "playground: the pdf text has its bibliography and subfigure captions, and no bundle url or mark", printed.iter().all(|t| txt.to_lowercase().contains(&t.to_lowercase())) && !absent.iter().any(|t| txt.contains(t)), txt}

    std::fs::create_dir_all(dir).unwrap();
    let single = dir.join("single.html");
    let e = export_to(cx, id, "main.tex", &single, BundleProfile::SingleFile);
    check! {c, "playground: the single-file export", e.is_ok() && single.is_file(), e}
    let figures: Vec<_> = e
        .iter()
        .flat_map(|e| &e.warnings)
        .filter(|w| w.kind == BundleWarningKind::Figure)
        .collect();
    check! {c, "playground: every figure resolves, one through the \\graphicspath of an \\input file", figures.is_empty(), figures}
    check! {c, "playground: no project writes", walk(root, None) == before, ""}
}

/// The Article tab's page of a paper with packages of its own, a plain and an
/// expl3 one, and then of that paper with a macro that nothing defines and a
/// package that does not exist.
fn own_packages(c: &mut Vec<String>, cx: &Service, root: &Path) {
    const PLAIN: &str = r"\ProvidesPackage{plain}
\newcommand\hello[1]{\textbf{Hello #1}}";
    const EXPL: &str = r"\ProvidesPackage{expl}
\RequirePackage{expl3}
\ExplSyntaxOn
\NewDocumentCommand\greet{m}{\textit{Greetings~#1}}
\ExplSyntaxOff";
    const MAIN: &str = r"\documentclass{article}
\usepackage{plain,expl}
\begin{document}
\section{Before} \hello{world}. \greet{there}.
\section{After} The end.
\end{document}";
    /// How the page marks what the converter cannot read.
    const ERROR: &str = "class=\"ltx_ERROR";
    let write = |name: &str, text: &str| std::fs::write(root.join(name), text).unwrap();
    write("plain.sty", PLAIN);
    write("expl.sty", EXPL);
    write("main.tex", MAIN);
    let id = cx.open(&root.to_string_lossy()).unwrap().id();
    let article = || {
        let (project, cancel) = (cx.project(id).unwrap(), CancelToken::default());
        let main = path("main.tex");
        let page = Export::Page(PageFor::Reader);
        // The source changes here with no compile between.
        let _ = std::fs::remove_file(page.dest(&project, main)?);
        let (page, _) = page.run(&project, cx.engine(), main, &cancel, &mut |_| {})?;
        Ok(article_view(&page)?.html)
    };
    let has = |page: &Result<String, String>, texts: &[&str]| {
        page.as_ref()
            .is_ok_and(|html| texts.iter().all(|t| html.contains(t)))
    };
    let (r, text) = compile(cx, id, "main.tex");
    check! {c, "own packages: the paper compiles", r.failure.is_none(), text}
    let page = article();
    check! {c, "own packages: the article has the text of both", has(&page, &["Hello world", "Greetings", "The end."]) && !has(&page, &[ERROR]), page}
    write(
        "main.tex",
        &MAIN
            .replace("{plain,expl}", "{plain,expl,notapackage}")
            .replace("The end.", r"\undefinedmacro{here} The end."),
    );
    let page = article();
    check! {c, "an article with an undefined macro and a missing package is whole", has(&page, &["Hello world", ERROR, "\\undefinedmacro", "The end."]), page}
}

/// Every built-in template and the welcome tour, as the app makes a project of
/// each in `parent`, compiles.
fn every_template(c: &mut Vec<String>, cx: &Service, parent: &Path) {
    let listed = mfw_project::templates::list().templates;
    for template in listed.iter().map(|t| t.id.as_str()).chain(["welcome"]) {
        let made = create_project(cx.dirs(), template, Some(&parent.to_string_lossy()), None);
        let opened = made.and_then(|made| Ok((cx.open(&made.path)?.id(), made.main)));
        let ran = opened.map(|(id, main)| compile(cx, id, main.as_str()));
        let good = |r: &CompileOutcome| r.failure.is_none() && r.pdf_path.is_some();
        check! {c, format!("the template {template} compiles"), ran.as_ref().is_ok_and(|(r, _)| good(r)), ran.map(|(_, text)| text)}
    }
}
