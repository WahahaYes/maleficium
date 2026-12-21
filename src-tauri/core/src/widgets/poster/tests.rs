use super::*;
use crate::widget_approval::{self, ApprovalRequired};
use crate::widgets::{WidgetRect, WidgetSource, widgets};

const REAL_PDF: &[u8] = include_bytes!("../../../testdata/interactive/main.pdf");
const REAL_SIDECAR: &str = include_str!("../../../testdata/interactive/main.mfw");
const GLB: &[u8] = include_bytes!("../../../../../e2e/fixtures/interactive/models/mesh.glb");
const SPEC: &[u8] =
    include_bytes!("../../../../../e2e/fixtures/interactive/charts/ablation.vl.json");
const CLIP: &[u8] = include_bytes!("../../../../../e2e/fixtures/interactive/media/clip.mp4");

/// The runtime users of `main.tex`'s widgets.
/// A job's `init` as the child sends it.
fn wire(job: &PosterJob) -> serde_json::Value {
    serde_json::to_value(&job.init).unwrap()
}

fn users_of(cx: &Core, id: &str) -> std::collections::BTreeMap<String, widget_approval::Users> {
    widget_approval::runtime_users(&widgets(cx, id, main_tex()).unwrap().widgets)
}

fn main_tex() -> &'static Utf8UnixPath {
    Utf8UnixPath::new("main.tex")
}

/// The real compile's pdf and sidecar (fig-mesh's options replaced by
/// `mesh_opts`) in a fresh project holding the widgets' files. Returns the
/// root id and the root.
fn project(cx: &Core, name: &str, mesh_opts: &str) -> (String, PathBuf) {
    let dir = crate::test_scratch::dir(&format!("poster-{name}"));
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
    let id = format!("poster-{name}");
    crate::fs::grant_root(cx, &id, &root.to_string_lossy()).unwrap();
    let o = crate::outputs::outputs_of(cx, &id, main_tex()).unwrap();
    let _ = std::fs::remove_dir_all(&o.outdir);
    std::fs::create_dir_all(&o.outdir).unwrap();
    std::fs::write(o.outdir.join(&o.pdf_name), REAL_PDF).unwrap();
    let side = REAL_SIDECAR.replace("|height=170.71652pt|", &format!("|{mesh_opts}|"));
    std::fs::write(o.outdir.join("main.mfw"), side).unwrap();
    (id, root)
}

/// Dirs no test shares, so each starts with an empty approval store.
fn dirs(name: &str) -> crate::Dirs {
    let base = crate::test_scratch::dir(&format!("poster-{name}-appdata"));
    let _ = std::fs::remove_dir_all(&base);
    crate::Dirs::under(&base)
}

/// What the cache makes of one widget of the last compile: its jobs, or
/// the approval its runtime waits for.
fn prepared(
    cx: &Core,
    id: &str,
    widget: &str,
) -> Result<Result<Vec<PosterJob>, ApprovalRequired>, String> {
    let paper = crate::widgets::read(cx, id, main_tex())?;
    let (list, theme) = (paper.list(), paper.theme);
    let w = list.widgets.iter().find(|w| w.id == widget).unwrap();
    match cache::keyed(cx, id, main_tex(), w, &theme, &users_of(cx, id))? {
        cache::Keyed::Approval(r) => Ok(Err(*r)),
        cache::Keyed::Cropped | cache::Keyed::NeedsPoster(_) => {
            Err(format!("{widget}: the cache keys no poster to render"))
        }
        cache::Keyed::Key(key, judged) => {
            jobs(cx, id, main_tex(), (w, &theme), &key, judged.as_deref()).map(Ok)
        }
    }
}

/// A built-in widget's jobs, under a stand-in key.
fn builtin_jobs(cx: &Core, id: &str, widget: &str) -> Result<Vec<PosterJob>, String> {
    let paper = crate::widgets::read(cx, id, main_tex())?;
    let (list, theme) = (paper.list(), paper.theme);
    let w = list.widgets.iter().find(|w| w.id == widget).unwrap();
    jobs(cx, id, main_tex(), (w, &theme), "k", None)
}

/// A built-in widget's one job.
fn job_of(cx: &Core, id: &str, widget: &str) -> PosterJob {
    let mut j = builtin_jobs(cx, id, widget).unwrap();
    assert_eq!(j.len(), 1);
    j.remove(0)
}

#[test]
fn a_model_job_carries_its_camera_size_sources_theme_and_policy() {
    let cx = &Core::default();
    let (id, _root) = project(
        cx,
        "model",
        "height=170.71652pt,camera=pos=0 0 3 target=0 0 0,size=320x240,background=fff",
    );
    let job = job_of(cx, &id, "fig-mesh");
    assert_eq!(job.size, (320, 240));
    assert!(job.exact);
    assert_eq!(job.timeout_ms, DEFAULT_TIMEOUT_MS);
    assert_eq!(job.bridge, PosterBridge::Required);
    assert_eq!(job.key, "k");
    let o = &wire(&job)["options"];
    assert_eq!(o["camera"], "1 0 0 0 0 1 0 0 0 0 1 0 0 0 3 1");
    assert_eq!(o["size"], "320x240");
    assert_eq!(o["background"], "#ffffff");
    assert_eq!(wire(&job)["type"], "init");
    assert_eq!(wire(&job)["protocol"], 1);
    assert_eq!(wire(&job)["runtime"], "model@1");
    assert_eq!(wire(&job)["theme"]["mode"], "light");
    // No theme record in this sidecar: the house values.
    assert_eq!(wire(&job)["theme"]["tokens"]["--m-figure-bg"], "#FFFFFF");
    assert_eq!(wire(&job)["sources"]["model"]["name"], "mesh.glb");
    assert_eq!(wire(&job)["sources"]["model"]["mime"], "model/gltf-binary");
    assert_eq!(job.sources, vec![("model".to_string(), GLB.to_vec())]);
    assert!(
        job.document
            .contains("Content-Security-Policy\" content=\"default-src 'none'")
    );
    assert!(job.document.contains("connect-src 'none'"));
    // The wire form: one JSON line, the bytes as base64, read back whole.
    let line = serde_json::to_string(&job).unwrap();
    assert!(!line.contains('\n'));
    assert_eq!(serde_json::from_str::<PosterJob>(&line).unwrap(), job);
}

#[test]
fn a_model_without_size_gets_one_from_its_box_and_a_chart_gets_scale_2() {
    let cx = &Core::default();
    let (id, _root) = project(cx, "defaults", "height=170.71652pt");
    let w = widgets(cx, &id, main_tex()).unwrap();
    let mesh = w.widgets.iter().find(|w| w.id == "fig-mesh").unwrap();
    let job = job_of(cx, &id, "fig-mesh");
    let want = (
        clamp_side((mesh.rect.x1 - mesh.rect.x0) * CSS_PER_PT * 2.0),
        clamp_side((mesh.rect.y1 - mesh.rect.y0) * CSS_PER_PT * 2.0),
    );
    assert_eq!(job.size, want);
    assert!(job.exact);
    assert_eq!(
        wire(&job)["options"]["size"],
        format!("{}x{}", want.0, want.1)
    );
    assert!(wire(&job)["options"].get("camera").is_none());

    let chart = job_of(cx, &id, "fig-chart");
    assert_eq!(wire(&chart)["options"]["scale"], 2);
    assert!(!chart.exact);
    assert_eq!(wire(&chart)["sources"]["spec"]["mime"], "application/json");
    // chart@1 runs on m-kit chart: the job's document carries its modules,
    // spliced ahead of the shell's own script as the reader would.
    let kit = crate::kit::KitSet::embedded();
    let at = |n: &str| chart.document.find(&kit.get(n).unwrap().source).unwrap();
    assert!(at("tooltip") < at("chart"));
    let shell = chart.document.rfind("<script>").unwrap();
    assert!(
        at("chart") < shell,
        "the modules come before the shell's script"
    );
    assert!(chart.size.0 >= params::MIN_SIDE && chart.size.1 >= params::MIN_SIDE);
}

#[test]
fn table_and_video_widgets_are_never_rendered() {
    let cx = &Core::default();
    let (id, _root) = project(cx, "refused", "height=170.71652pt");
    for (w, want) in [
        ("tab-results", "table@1 posters are cropped from the PDF"),
        (
            "fig-clip",
            "video@1 posters come from the document; give it poster= or at=",
        ),
    ] {
        let e = builtin_jobs(cx, &id, w).unwrap_err();
        assert!(e.contains(want), "{w}: {e}");
    }
}

/// `from` replaced by `to` in the sidecar (fig-clip's recorded options).
fn edit_sidecar(cx: &Core, id: &str, from: &str, to: &str) {
    let o = crate::outputs::outputs_of(cx, id, main_tex()).unwrap();
    let side = std::fs::read_to_string(o.outdir.join("main.mfw")).unwrap();
    assert!(side.contains(from));
    std::fs::write(o.outdir.join("main.mfw"), side.replace(from, to)).unwrap();
}

#[test]
fn a_video_with_a_moment_renders_that_frame() {
    let cx = &Core::default();
    let (id, _root) = project(cx, "video-at", "height=170.71652pt");
    edit_sidecar(cx, &id, "remote=,sha256=|", "remote=,sha256=,at=1.50|");
    let list = widgets(cx, &id, main_tex()).unwrap();
    let clip = list.widgets.iter().find(|w| w.id == "fig-clip").unwrap();
    let video = &clip.kind.builtin().unwrap().manifest;
    assert_eq!(poster_moment(clip, video), Some(1.5));
    assert!(renders_poster(clip, video));
    let mesh = list.widgets.iter().find(|w| w.id == "fig-mesh").unwrap();
    let model = &mesh.kind.builtin().unwrap().manifest;
    assert_eq!(
        poster_moment(mesh, model),
        None,
        "only an author runtime seeks"
    );
    let job = job_of(cx, &id, "fig-clip");
    assert_eq!(job.moment, Some(1.5));
    assert_eq!(wire(&job)["runtime"], "video@1");
    assert_eq!(wire(&job)["options"]["at"], serde_json::json!(1.5));
    assert_eq!(wire(&job)["sources"]["video"]["name"], "clip.mp4");
    assert_eq!(job.sources[0].1, CLIP);
    // The PNG takes the video's own size; the frame is the widget's box.
    assert!(!job.exact);
    let rect = (clip.rect.x1 - clip.rect.x0) * CSS_PER_PT;
    assert_eq!(job.size.0, clamp_side(rect));
    edit_sidecar(cx, &id, "at=1.50", "at=soon");
    let e = widgets(cx, &id, main_tex()).unwrap_err();
    assert!(e.contains("at= is a time in seconds"), "{e}");
}

/// A job of `size` for checks, `exact` when it fixes the PNG size.
fn test_job(exact: bool) -> PosterJob {
    PosterJob {
        widget: "w".into(),
        key: "k".into(),
        document: String::new(),
        init: BridgeInit {
            kind: InitType::Init,
            protocol: 1,
            widget_id: "w".into(),
            runtime: String::new(),
            alt: String::new(),
            options: Map::new(),
            theme: InitTheme {
                mode: Mode::Light,
                tokens: BTreeMap::new(),
            },
            sources: BTreeMap::new(),
            params: None,
            selections: None,
        },
        sources: vec![],
        size: (4, 3),
        exact,
        moment: None,
        pair: None,
        bridge: PosterBridge::Required,
        timeout_ms: 1000,
    }
}

#[test]
fn a_seek_job_refuses_a_blank_frame() {
    let mut job = test_job(false);
    let flat = rgb_png(4, 3, [30, 30, 30], [30, 30, 30]);
    // Not a seek: a flat snapshot is still a poster (a model's empty view).
    assert!(job.finish(&flat).is_ok());
    job.moment = Some(1.0);
    // Fully transparent, as WebKitGTK's GL video sink reads a frame back.
    let clear = {
        use png::{BitDepth, ColorType, Encoder};
        let mut buf = Vec::new();
        {
            let mut enc = Encoder::new(&mut buf, 4, 3);
            enc.set_color(ColorType::Rgba);
            enc.set_depth(BitDepth::Eight);
            enc.write_header()
                .unwrap()
                .write_image_data(&[0; 4 * 3 * 4])
                .unwrap();
        }
        buf
    };
    for blank in [flat, clear, png(4, 3)] {
        let e = job.finish(&blank).unwrap_err();
        assert_eq!(e.cause, PosterCause::Blank);
        assert!(e.message.contains("frame came back blank"), "{e}");
    }
    let frame = rgb_png(4, 3, [30, 30, 30], [200, 200, 200]);
    assert_eq!(job.finish(&frame).unwrap(), (4, 3));
}

#[test]
fn only_shipped_runtimes_render() {
    let cx = &Core::default();
    let (id, _root) = project(cx, "runtimes", "height=170.71652pt");
    edit_sidecar(cx, &id, "|model|model@1|", "|model|mystery@9|");
    let e = builtin_jobs(cx, &id, "fig-mesh").unwrap_err();
    assert!(e.contains("no mystery@9 runtime"), "{e}");
}

fn png(w: u32, h: u32) -> Vec<u8> {
    let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    b.extend_from_slice(&w.to_be_bytes());
    b.extend_from_slice(&h.to_be_bytes());
    b.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
    b
}

#[test]
fn finish_checks_the_png_the_child_sent() {
    let mut job = test_job(true);
    let e = job.finish(&png(5, 3)).unwrap_err();
    assert_eq!(e.cause, PosterCause::Invalid);
    assert!(e.message.contains("is 5x3, expected 4x3"), "{e}");
    assert!(job.finish(b"not a png at all, no").is_err());
    assert_eq!(job.finish(&png(4, 3)).unwrap(), (4, 3));
    job.exact = false;
    assert_eq!(job.finish(&png(9, 9)).unwrap(), (9, 9));
}

#[test]
fn a_reply_carries_the_snapshot_png_or_why_not() {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD.encode(png(4, 3));
    let ok = PosterReply::of("w", Ok(format!("data:image/png;base64,{b64}")));
    assert_eq!(ok.png_base64.as_deref(), Some(b64.as_str()));
    assert_eq!(ok.png().unwrap(), png(4, 3));
    let jpeg = PosterReply::of("w", Ok("data:image/jpeg;base64,AAAA".into()));
    assert!(
        jpeg.png()
            .unwrap_err()
            .message
            .contains("not a PNG data URL")
    );
    let failed = PosterReply::of(
        "w",
        Err(PosterError::new(
            PosterCause::Timeout,
            "widget w: no poster within 3000 ms".into(),
        )),
    );
    assert_eq!(
        serde_json::to_string(&failed).unwrap(),
        r#"{"widget":"w","error":{"cause":"timeout","message":"widget w: no poster within 3000 ms"}}"#
    );
    let garbled = PosterReply {
        widget: "w".into(),
        png_base64: Some("***".into()),
        error: None,
    };
    assert!(
        garbled
            .png()
            .unwrap_err()
            .message
            .contains("not valid base64")
    );
}

fn widget(poster: Option<&str>) -> Widget {
    Widget {
        id: "w".into(),
        kind: WidgetType::parse("model").unwrap(),
        runtime: Some("model@1".into()),
        label: None,
        figure: None,
        theme: "house".into(),
        poster: poster.map(Into::into),
        sources: vec![WidgetSource {
            role: "model".into(),
            path: "m.glb".into(),
        }],
        options: vec![],
        alt: "a".into(),
        page: 1,
        rect: WidgetRect {
            x0: 0.0,
            y0: 0.0,
            x1: 1.0,
            y1: 1.0,
        },
        plate: None,
        line_width: None,
        at: None,
        lost_poster: None,
        binds: Vec::new(),
    }
}

#[test]
fn an_explicit_poster_wins_over_a_cached_one_and_a_placeholder_comes_last() {
    let dir = crate::test_scratch::dir("poster-precedence");
    std::fs::create_dir_all(&dir).unwrap();
    let cached = dir.join("cached.png");
    std::fs::write(&cached, png(2, 2)).unwrap();
    assert_eq!(
        poster_source(&widget(Some("figures/mesh.png")), Some(&cached)),
        PosterSource::Explicit("figures/mesh.png".into())
    );
    assert_eq!(
        poster_source(&widget(None), Some(&cached)),
        PosterSource::Cached(cached.clone())
    );
    assert_eq!(
        poster_source(&widget(Some("")), Some(&dir.join("missing.png"))),
        PosterSource::Placeholder
    );
    assert_eq!(
        poster_source(&widget(None), None),
        PosterSource::Placeholder
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_job_takes_its_tokens_from_the_sidecars_theme_record() {
    let cx = &Core::default();
    let (id, _root) = project(cx, "themed", "height=170.71652pt");
    let o = crate::outputs::outputs_of(cx, &id, main_tex()).unwrap();
    let cream = include_str!("../../../testdata/theme/cream-times.mfw");
    let side = std::fs::read_to_string(o.outdir.join("main.mfw")).unwrap();
    let themed = format!("{side}{}", cream.strip_prefix("mfw 1\n").unwrap());
    std::fs::write(o.outdir.join("main.mfw"), themed).unwrap();
    let job = job_of(cx, &id, "fig-chart");
    assert_eq!(wire(&job)["theme"]["mode"], "light");
    assert_eq!(wire(&job)["theme"]["tokens"]["--m-figure-bg"], "#FFF8E7");
    assert_eq!(wire(&job)["theme"]["tokens"]["--m-cat-1"], "#2A78D6");
}

#[test]
fn a_poster_renders_with_the_papers_light_tokens() {
    let cream = include_str!("../../../testdata/theme/cream-times.mfw");
    let theme = crate::widgets::Paper::parse(cream, None).unwrap().theme;
    let t = poster_tokens(&theme);
    assert_eq!(
        t["--m-figure-bg"], "#FFF8E7",
        "the page colour, not the house white"
    );
    assert_eq!(t["--m-figure-ink"], "#1E1B24");
    assert_eq!(t.len(), crate::theme::TOKENS.len());
    assert_eq!(poster_tokens(&Theme::house())["--m-figure-bg"], "#FFFFFF");
}

// ---- html folders: the approval gate ------------------------------------

/// The fixture's html folder, as its widget names it.
const HTML: &str = "html:widgets/demo";

/// The probe's script, as an approved snapshot would carry it.
const PROBE_JS: &str = "window.__probe='MARKER-RAN';";

/// A project whose html folder `widgets/demo` loads the probe script, with
/// its own approval store.
struct Html {
    cx: Core,
    id: String,
    root: PathBuf,
}

impl Html {
    fn new(name: &str) -> Self {
        let cx = Core::with_dirs(dirs(name));
        let (id, root) = project(&cx, name, "height=170.71652pt");
        // No poster= of its own: the auto-poster is the only picture.
        edit_sidecar(&cx, &id, "|figures/demo.png|", "||");
        let h = Html { cx, id, root };
        h.write(
            "index.html",
            "<!doctype html><title>probe</title><script src=\"probe.js\"></script>",
        );
        h.write("probe.js", PROBE_JS);
        h
    }
    fn write(&self, rel: &str, text: &str) {
        let p = self.root.join("widgets/demo").join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    fn digest(&self) -> String {
        let users = widget_approval::Users {
            widgets: vec!["fig-demo".into()],
            ..Default::default()
        };
        widget_approval::Reader(&self.cx)
            .check(&self.id, HTML, &users)
            .unwrap()
            .snapshot
            .digest
    }
    fn decide(&self, decision: widget_approval::RuntimeDecision) {
        widget_approval::Writer(&self.cx)
            .decide(&widget_approval::RuntimeDecisionParams {
                root_id: self.id.clone(),
                main_rel: "main.tex".into(),
                runtime: HTML.into(),
                digest: self.digest(),
                decision,
            })
            .unwrap();
    }
    fn approve(&self) {
        self.decide(widget_approval::RuntimeDecision::Approved);
    }
    fn auto(&self) {
        widget_approval::Writer(&self.cx)
            .set_auto(&widget_approval::WidgetAutoApproveParams {
                root_id: self.id.clone(),
                on: true,
            })
            .unwrap();
    }
    fn prepared(&self) -> Result<Result<Vec<PosterJob>, ApprovalRequired>, String> {
        prepared(&self.cx, &self.id, "fig-demo")
    }
    /// The approval the demo waits for; panics when it has jobs.
    fn approval(&self) -> ApprovalRequired {
        self.prepared().unwrap().unwrap_err()
    }
    /// The demo's one job's document; panics when it waits for approval.
    fn document(&self) -> String {
        let jobs = self.prepared().unwrap().unwrap();
        assert_eq!(jobs.len(), 1, "an html folder renders once");
        jobs[0].document.clone()
    }
}

impl Drop for Html {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
        let _ = std::fs::remove_dir_all(self.cx.dirs().data());
    }
}

#[test]
fn an_unapproved_html_folder_gets_no_job() {
    let h = Html::new("html-unapproved");
    let r = h.approval();
    assert_eq!(r.widget, "fig-demo");
    assert_eq!(
        r.cause,
        maleficium_events::WidgetApprovalCause::NeverApproved
    );
    assert_eq!(r.digest, h.digest());
}

#[test]
fn an_approved_html_folder_runs_the_bytes_that_were_approved() {
    let h = Html::new("html-approved");
    h.approve();
    let jobs = h.prepared().unwrap().unwrap();
    let j = &jobs[0];
    assert!(
        j.document.contains(&format!("<script>{PROBE_JS}</script>")),
        "{}",
        j.document
    );
    assert!(
        j.document.contains("connect-src 'none'"),
        "a poster render never reaches the network"
    );
    assert_eq!(wire(j)["runtime"], HTML);
    assert_eq!(wire(j)["widgetId"], "fig-demo");
    assert!(j.sources.is_empty() && !j.exact);
    assert_eq!(j.pair, None, "an html folder renders once");
    assert_eq!(
        j.bridge,
        PosterBridge::Optional,
        "a folder that never says ready ends its render once it loads"
    );
    assert_eq!(j.timeout_ms, CUSTOM_TIMEOUT_MS);
}

#[test]
fn an_edit_after_approval_stops_rendering_until_it_is_approved_again() {
    let h = Html::new("html-edited");
    h.approve();
    h.write("probe.js", "window.__probe='MARKER-RAN'; /* edited */");
    assert_eq!(
        h.approval().cause,
        maleficium_events::WidgetApprovalCause::ChangedSinceApproval
    );
    h.approve();
    assert!(h.document().contains("/* edited */"));
    // Revoked: nothing runs, auto-approval included.
    h.decide(widget_approval::RuntimeDecision::Revoked);
    assert_eq!(
        h.approval().cause,
        maleficium_events::WidgetApprovalCause::Revoked
    );
}

#[test]
fn the_jobs_run_the_snapshot_it_was_judged_on() {
    let h = Html::new("html-snapshot");
    h.approve();
    let paper = crate::widgets::read(&h.cx, &h.id, main_tex()).unwrap();
    let (list, theme) = (paper.list(), paper.theme);
    let w = list.widgets.iter().find(|w| w.id == "fig-demo").unwrap();
    let cache::Keyed::Key(key, judged) =
        cache::keyed(&h.cx, &h.id, main_tex(), w, &theme, &users_of(&h.cx, &h.id)).unwrap()
    else {
        panic!("approved, keyed");
    };
    // The folder changes once it is judged: the jobs still run the approved
    // snapshot, never a second read.
    h.write("probe.js", "window.__probe='SWAPPED';");
    let jobs = jobs(
        &h.cx,
        &h.id,
        main_tex(),
        (w, &theme),
        &key,
        judged.as_deref(),
    )
    .unwrap();
    assert!(
        jobs[0].document.contains("MARKER-RAN") && !jobs[0].document.contains("SWAPPED"),
        "{}",
        jobs[0].document
    );
    // And the swapped folder is unapproved for the next pass.
    h.approval();
}

#[test]
fn auto_approval_never_covers_new_declared_origins_and_origins_stay_off() {
    let h = Html::new("html-origins");
    h.auto();
    // Never approved: auto mode does not cover a first run.
    assert_eq!(
        h.approval().cause,
        maleficium_events::WidgetApprovalCause::NeverApproved
    );
    h.approve();
    h.write("probe.js", "window.__probe='MARKER-RAN'; /* edited */");
    // An edit without new origins: auto mode lets it run.
    assert!(h.document().contains("/* edited */"));
    h.write(
        "widget.json",
        r#"{"csp":{"connectDomains":["https://api.example.org"],"frameDomains":["https://embed.example.org"]}}"#,
    );
    assert_eq!(
        h.approval().cause,
        maleficium_events::WidgetApprovalCause::DeclaredOriginsChanged
    );
    // The user approves it with its origins: a poster render still gets
    // none of them.
    h.approve();
    let doc = h.document();
    assert!(
        doc.contains("connect-src 'none'")
            && !doc.contains("api.example.org")
            && !doc.contains("frame-src")
            && !doc.contains("embed.example.org"),
        "{doc}"
    );
}

#[cfg(unix)]
#[test]
fn symlinks_special_files_and_oversize_folders_never_run() {
    let h = Html::new("html-refuse");
    h.approve();
    let demo = h.root.join("widgets/demo");
    std::os::unix::fs::symlink("/etc/hostname", demo.join("leak.txt")).unwrap();
    assert!(h.prepared().unwrap_err().contains("symlink"));
    std::fs::remove_file(demo.join("leak.txt")).unwrap();

    let fifo = std::ffi::CString::new(demo.join("pipe").to_string_lossy().as_bytes()).unwrap();
    // SAFETY: a plain mkfifo on a path we own.
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    assert!(h.prepared().unwrap_err().contains("not a regular file"));
    std::fs::remove_file(demo.join("pipe")).unwrap();

    std::fs::create_dir_all(demo.join("many")).unwrap();
    for i in 0..widget_approval::MAX_FILES {
        std::fs::write(demo.join(format!("many/{i}")), "").unwrap();
    }
    assert!(h.prepared().unwrap_err().contains("more than"));
    std::fs::remove_dir_all(demo.join("many")).unwrap();

    // Back as approved: it runs again.
    assert!(h.document().contains("MARKER-RAN"));
}

#[test]
fn first_party_runtime_widgets_render_without_any_approval() {
    let h = Html::new("html-exempt");
    for w in ["fig-mesh", "fig-chart"] {
        assert!(prepared(&h.cx, &h.id, w).unwrap().is_ok(), "{w}");
    }
}

// ---- custom runtimes: the proposed-poster gate ---------------------------------

/// fig-chart as a custom widget on the heatmap sample, with no poster= of
/// its own: the runtime may propose one. Mirrors the bundle tests' project.
const HEAT_CUSTOM: &str = "widget|fig-chart|custom|heatmap@1|||house||primary=data/grid.csv|height=142.26378pt,scheme=div|Ablation chart";
const GRID: &str = "0,1,2,3,4,5\n1,2,3,4,5,4\n2,3,4,5,4,3\n3,4,5,4,3,2\n4,5,4,3,2,1\n";

/// A real 8-bit RGB PNG: the top half one colour, the bottom half another
/// (equal halves are blank, split halves never are).
fn rgb_png(w: u32, h: u32, top: [u8; 3], bottom: [u8; 3]) -> Vec<u8> {
    use png::{BitDepth, ColorType, Encoder};
    let mut px = Vec::with_capacity(w as usize * h as usize * 3);
    for y in 0..h {
        let c = if y < h.div_ceil(2) { top } else { bottom };
        for _ in 0..w {
            px.extend_from_slice(&c);
        }
    }
    let mut buf = Vec::new();
    {
        let mut enc = Encoder::new(&mut buf, w, h);
        enc.set_color(ColorType::Rgb);
        enc.set_depth(BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&px).unwrap();
    }
    buf
}

fn copy_sample(to: &Path) {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../embed-runtime/samples/heatmap@1");
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let t = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_sample_dir(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), &t).unwrap();
        }
    }
}

fn copy_sample_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let t = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_sample_dir(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), &t).unwrap();
        }
    }
}

/// A custom widget project with its own approval store: the heatmap sample
/// installed, its grid source present, fig-chart on `heat` (no poster=
/// unless the line says so).
struct CustomRt {
    cx: Core,
    id: String,
    root: PathBuf,
}

impl CustomRt {
    fn new(name: &str, heat: &str) -> Self {
        let cx = Core::with_dirs(dirs(name));
        let (id, root) = project(&cx, name, "height=170.71652pt");
        let chart = "widget|fig-chart|chart|chart@1|||house|figures/chart.png|spec=charts/ablation.vl.json|height=142.26378pt|Ablation chart";
        edit_sidecar(&cx, &id, chart, heat);
        std::fs::create_dir_all(root.join("data")).unwrap();
        std::fs::write(root.join("data/grid.csv"), GRID).unwrap();
        copy_sample(&root.join("runtimes/heatmap@1"));
        CustomRt { cx, id, root }
    }
    fn prepared(&self) -> Result<Result<Vec<PosterJob>, ApprovalRequired>, String> {
        prepared(&self.cx, &self.id, "fig-chart")
    }
    fn approval(&self) -> ApprovalRequired {
        self.prepared().unwrap().unwrap_err()
    }
    fn check(&self) -> widget_approval::RuntimeChecked {
        widget_approval::Reader(&self.cx)
            .check(
                &self.id,
                "heatmap@1",
                &crate::widget_approval::Users {
                    widgets: vec!["fig-chart".into()],
                    ..Default::default()
                },
            )
            .unwrap()
    }
    fn decide(&self, decision: widget_approval::RuntimeDecision) {
        let digest = self.check().snapshot.digest;
        widget_approval::Writer(&self.cx)
            .decide(&widget_approval::RuntimeDecisionParams {
                root_id: self.id.clone(),
                main_rel: "main.tex".into(),
                runtime: "heatmap@1".into(),
                digest,
                decision,
            })
            .unwrap();
    }
    fn edit_manifest(&self, from: &str, to: &str) {
        let m = self.root.join("runtimes/heatmap@1/runtime.json");
        let text = std::fs::read_to_string(&m).unwrap().replace(from, to);
        assert_ne!(text, std::fs::read_to_string(&m).unwrap());
        std::fs::write(&m, text).unwrap();
    }
}

#[test]
fn a_custom_widget_proposes_only_while_its_runtime_is_approved() {
    let c = CustomRt::new("custom-unapproved", HEAT_CUSTOM);
    let r = c.approval();
    assert_eq!(r.widget, "fig-chart");
    assert_eq!(
        r.cause,
        maleficium_events::WidgetApprovalCause::NeverApproved
    );
    assert_eq!(r.digest, c.check().snapshot.digest);
}

#[test]
fn a_revoked_runtime_proposes_nothing() {
    let c = CustomRt::new("custom-revoked", HEAT_CUSTOM);
    c.decide(widget_approval::RuntimeDecision::Revoked);
    assert_eq!(
        c.approval().cause,
        maleficium_events::WidgetApprovalCause::Revoked
    );
}

#[test]
fn a_missing_runtime_is_an_error_not_a_proposal() {
    let cx = Core::default();
    let (id, _root) = project(&cx, "custom-missing", "height=170.71652pt");
    edit_sidecar(
        &cx,
        &id,
        "widget|fig-chart|chart|chart@1|||house|figures/chart.png|spec=charts/ablation.vl.json|height=142.26378pt|Ablation chart",
        "widget|fig-chart|custom|nope@1|||house||primary=data/grid.csv|height=142.26378pt|Ablation chart",
    );
    let e = prepared(&cx, &id, "fig-chart").unwrap_err();
    assert!(e.contains("not installed"), "{e}");
}

#[test]
fn an_invalid_runtime_is_an_error() {
    let c = CustomRt::new("custom-invalid", HEAT_CUSTOM);
    c.edit_manifest("\"heatmap\"", "\"heatmop\"");
    let e = c.prepared().unwrap_err();
    assert!(e.contains("heatmop"), "{e}");
}

#[test]
fn an_approved_runtime_proposes_the_judged_bytes_in_both_modes() {
    let c = CustomRt::new("custom-approved", HEAT_CUSTOM);
    c.decide(widget_approval::RuntimeDecision::Approved);
    let jobs = c.prepared().unwrap().unwrap();
    let [light, dark] = jobs.as_slice() else {
        panic!("a proposal is a light and a dark job: {jobs:?}");
    };
    assert_eq!(
        (light.pair, dark.pair),
        (Some(Mode::Light), Some(Mode::Dark))
    );
    assert_eq!(wire(light)["theme"]["mode"], "light");
    assert_eq!(wire(dark)["theme"]["mode"], "dark");
    assert_ne!(
        wire(light)["theme"]["tokens"],
        wire(dark)["theme"]["tokens"],
        "the two modes answer different tokens"
    );
    assert_eq!(light.key, dark.key);
    assert_eq!(light.document, dark.document);
    assert!(
        light.document.contains("Heatmap"),
        "the package's page is the document"
    );
    assert_eq!(wire(light)["runtime"], "heatmap@1");
    assert_eq!(wire(light)["options"]["scheme"], "div");
    assert_eq!(
        wire(light)["sources"]["data"]["sha256"],
        Value::from(sha_of(GRID.as_bytes()))
    );
    let init_text = serde_json::to_string(&light.init).unwrap();
    assert!(
        !init_text.contains("bytes"),
        "source bytes never ride the init"
    );
    assert_eq!(
        light.sources,
        vec![("data".to_string(), GRID.as_bytes().to_vec())]
    );
    assert!(!light.exact);
    assert_eq!(
        light.bridge,
        PosterBridge::Required,
        "a package answers the bridge"
    );
    assert_eq!(light.timeout_ms, CUSTOM_TIMEOUT_MS);

    // Its poster strategy works as a built-in's: `author` renders the
    // moment the widget names, once, and nothing without one; `crop`
    // renders nothing.
    c.edit_manifest(
        "\"license\": \"MIT-0\",",
        "\"license\": \"MIT-0\",\n  \"poster\": \"author\",",
    );
    c.edit_manifest(
        "\"properties\": {",
        "\"properties\": {\n      \"at\": {\"type\": \"number\", \"format\": \"time\"},",
    );
    edit_sidecar(&c.cx, &c.id, "scheme=div|", "scheme=div,at=1.50|");
    c.decide(widget_approval::RuntimeDecision::Approved);
    let jobs = c.prepared().unwrap().unwrap();
    let [frame] = jobs.as_slice() else {
        panic!("a moment is one job: {jobs:?}");
    };
    assert_eq!((frame.moment, frame.pair), (Some(1.5), None));
    edit_sidecar(&c.cx, &c.id, "scheme=div,at=1.50|", "scheme=div|");
    let e = c.prepared().unwrap_err();
    assert!(e.contains("the cache keys no poster to render"), "{e}");
    c.edit_manifest("\"poster\": \"author\"", "\"poster\": \"crop\"");
    c.decide(widget_approval::RuntimeDecision::Approved);
    let e = c.prepared().unwrap_err();
    assert!(e.contains("the cache keys no poster to render"), "{e}");
}

#[test]
fn proposals_must_be_sane_non_blank_pngs_that_answer_the_theme() {
    let job = PosterJob {
        pair: Some(Mode::Light),
        ..test_job(false)
    };
    let red = rgb_png(4, 3, [200, 10, 10], [200, 10, 10]);
    let split = rgb_png(4, 3, [200, 10, 10], [10, 10, 200]);
    let other = rgb_png(4, 3, [10, 10, 200], [200, 10, 10]);
    let e = finish_pair(&job, b"not a png at all", &split).unwrap_err();
    assert!(e.message.contains("light snapshot is not a PNG"), "{e}");
    let e = finish_pair(&job, &red, &split).unwrap_err();
    assert!(e.message.contains("light snapshot is blank"), "{e}");
    let e = finish_pair(&job, &split, &red).unwrap_err();
    assert!(e.message.contains("dark snapshot is blank"), "{e}");
    let e = finish_pair(&job, &split, &split).unwrap_err();
    assert!(e.message.contains("match"), "{e}");
    let wide = rgb_png(4097, 1, [1, 2, 3], [1, 2, 3]);
    let e = finish_pair(&job, &wide, &other).unwrap_err();
    assert!(e.message.contains("4097x1"), "{e}");
    let sized = PosterJob {
        exact: true,
        ..job.clone()
    };
    let big = rgb_png(5, 3, [200, 10, 10], [10, 10, 200]);
    let e = finish_pair(&sized, &big, &other).unwrap_err();
    assert!(e.message.contains("is 5x3, expected 4x3"), "{e}");
    assert_eq!(finish_pair(&job, &split, &other).unwrap(), (4, 3));
}
