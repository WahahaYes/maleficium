//! Auto-posters: everything about rendering one widget to a still image
//! except the webview. [`jobs`] builds a widget's [`PosterJob`]s (the
//! runtime document under its widget policy, the bridge `init` body, the
//! source bytes, the frame size and the time limit); the poster child
//! (`maleficium --render-posters`) runs each in a hidden window and returns
//! the runtime's PNG; [`PosterJob::finish`] checks it.
//!
//! Every runtime renders by its poster strategy: `render` (`model@1`,
//! `chart@1`), or `author` when its widget names a moment of its media
//! ([`poster_moment`]: `video@1`'s `at=`); a `crop` runtime's poster is its
//! typeset area (a table's rows). Built-ins render without approval. A moment's job seeks
//! there and snapshots the frame ([`PosterJob::moment`]): the child turns
//! hardware acceleration off in its view, and `finish` refuses a blank
//! frame.
//!
//! A `custom` widget is author code and may propose its poster, built only
//! from the runtime snapshot the cache judged approved, so the bytes that
//! run are the bytes that were approved. Its declared origins are not
//! reachable from a poster render. A package's `render` proposal renders
//! twice, once per colour mode ([`PosterJob::pair`]): both snapshots must
//! be sane, non-blank PNGs that differ (the runtime answers the theme), and
//! the light one is the poster. An html folder and a moment render once.
//! An html folder need not speak the bridge: one that has not sent `ready`
//! once its frame has loaded has no rendered poster ([`PosterBridge`]), and
//! the render ends at once with [`PosterCause::NoBridge`].
//!
//! Poster precedence for a widget is [`poster_source`]: an explicit
//! `poster=` always wins, then a cached auto-poster, then a placeholder.

use super::{Widget, WidgetSource, WidgetType, params};
use crate::Core;
use crate::bundle::{fold, sha_of};
use crate::runtimes::{OptionFormat, PosterStrategy, RuntimeManifest};
use crate::theme::{Mode, Theme};
use crate::widget_approval::RuntimeSnapshot;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use typed_path::Utf8UnixPath;

/// A first-party render's time limit.
const DEFAULT_TIMEOUT_MS: u64 = 20_000;
/// A custom proposal's time limit per colour mode: author code that never
/// answers the snapshot request costs each compile this long.
const CUSTOM_TIMEOUT_MS: u64 = 10_000;
/// CSS pixels per PDF point.
const CSS_PER_PT: f64 = 96.0 / 72.0;
/// Default poster pixels per CSS pixel (192 dpi against the page).
const DEFAULT_DENSITY: u32 = 2;
/// The largest snapshot accepted.
const MAX_SNAPSHOT: usize = 8 * 1024 * 1024;
/// A proposal's sides must fit in these pixels.
const MAX_PROPOSAL_SIDE: u32 = 4096;
/// The prefix of the snapshot data URL a runtime answers with.
const PNG_DATA_URL: &str = "data:image/png;base64,";

/// One render the poster child runs, decided here. The child gets it as one
/// JSON line and answers with one [`PosterReply`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PosterJob {
    pub widget: String,
    /// The cache key the poster is written under.
    pub key: String,
    /// The runtime document with the widget policy as its first element.
    pub document: String,
    /// The bridge `init` body: sources carry name, mime and sha256; the
    /// child serves each one's bytes from [`sources`](Self::sources).
    pub init: BridgeInit,
    /// Each source's bytes under its role key, base64 on the wire.
    #[serde(with = "b64_sources")]
    pub sources: Vec<(String, Vec<u8>)>,
    /// The frame's size in CSS pixels.
    pub size: (u32, u32),
    /// The PNG must be exactly `size`.
    pub exact: bool,
    /// The moment of the widget's media the poster is a frame of
    /// ([`poster_moment`]). On Linux the child turns hardware acceleration
    /// off in the view (WebKitGTK's GL video sink reads back a transparent
    /// frame), and [`finish`](Self::finish) refuses a blank snapshot.
    pub moment: Option<f64>,
    /// One half of a custom proposal's light and dark pair, in this mode.
    pub pair: Option<Mode>,
    /// Whether the runtime must answer the bridge.
    pub bridge: PosterBridge,
    pub timeout_ms: u64,
}

/// Whether a job's runtime must answer the bridge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PosterBridge {
    /// A runtime: the renderer waits for `ready` until the time limit.
    Required,
    /// An html folder: one that has not sent `ready` once its frame has
    /// loaded has no rendered poster, and the render ends then.
    Optional,
}

mod b64_sources {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &[(String, Vec<u8>)], s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(v.iter().map(|(k, b)| (k, STANDARD.encode(b))))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        d: D,
    ) -> Result<Vec<(String, Vec<u8>)>, D::Error> {
        Vec::<(String, String)>::deserialize(d)?
            .into_iter()
            .map(|(k, b)| {
                STANDARD
                    .decode(b)
                    .map(|b| (k, b))
                    .map_err(serde::de::Error::custom)
            })
            .collect()
    }
}

/// Why a widget got no poster from its render.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS,
)]
#[serde(rename_all = "kebab-case")]
pub enum PosterCause {
    /// The runtime, or the poster child, ran past its time limit.
    Timeout,
    /// The snapshot came back blank.
    Blank,
    /// The host has no display for the poster child's window.
    NoDisplay,
    /// The poster child, its window or the runtime failed before a snapshot.
    Crashed,
    /// The program was updated under the session: the child refused to run.
    Updated,
    /// The snapshot failed its checks: not a PNG, the wrong size, or a pair
    /// whose light and dark halves match.
    Invalid,
    /// An html folder that does not answer the bridge: only `poster=` gives
    /// it a poster.
    NoBridge,
}

/// A render that gave no poster: its cause, and the sentence for the log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PosterError {
    pub cause: PosterCause,
    pub message: String,
}

impl PosterError {
    pub fn new(cause: PosterCause, message: String) -> Self {
        Self { cause, message }
    }
}

impl std::fmt::Display for PosterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// One widget whose poster failed to render in a compile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, schemars::JsonSchema, ts_rs::TS)]
pub struct PosterFailure {
    pub widget: String,
    pub cause: PosterCause,
}

/// The poster child's answer to one job: the runtime's PNG, base64, or why
/// there is none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PosterReply {
    pub widget: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub png_base64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<PosterError>,
}

impl PosterReply {
    /// The reply for a render that ended with the runtime's snapshot (a PNG
    /// data URL) or an error.
    pub fn of(widget: &str, snapshot: Result<String, PosterError>) -> Self {
        let (png_base64, error) = match snapshot {
            Ok(url) => match url.strip_prefix(PNG_DATA_URL) {
                Some(b64) => (Some(b64.to_string()), None),
                None => (
                    None,
                    Some(PosterError::new(
                        PosterCause::Invalid,
                        format!("widget {widget}: the snapshot is not a PNG data URL"),
                    )),
                ),
            },
            Err(e) => (None, Some(e)),
        };
        Self {
            widget: widget.to_string(),
            png_base64,
            error,
        }
    }

    /// The PNG's bytes, or the error the child gave.
    pub fn png(self) -> Result<Vec<u8>, PosterError> {
        use base64::Engine;
        match (self.png_base64, self.error) {
            (Some(b64), None) => base64::engine::general_purpose::STANDARD
                .decode(b64)
                .map_err(|e| {
                    PosterError::new(
                        PosterCause::Invalid,
                        format!(
                            "widget {}: the snapshot is not valid base64: {e}",
                            self.widget
                        ),
                    )
                }),
            (_, Some(e)) => Err(e),
            (None, None) => Err(PosterError::new(
                PosterCause::Invalid,
                format!("widget {}: the poster child sent no PNG", self.widget),
            )),
        }
    }
}

/// Where a widget's poster comes from, in precedence order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PosterSource {
    /// The document's own `poster=` (relative to the main file).
    Explicit(String),
    /// An auto-poster rendered earlier.
    Cached(PathBuf),
    /// Nothing yet: a labelled placeholder stands in.
    Placeholder,
}

/// An explicit `poster=` always wins; a cached auto-poster that exists comes
/// next; otherwise a placeholder.
pub fn poster_source(w: &Widget, cached: Option<&Path>) -> PosterSource {
    if let Some(p) = w.poster.as_deref().filter(|p| !p.is_empty()) {
        return PosterSource::Explicit(p.to_string());
    }
    match cached {
        Some(c) if c.is_file() => PosterSource::Cached(c.to_path_buf()),
        _ => PosterSource::Placeholder,
    }
}

/// The moment of its media widget `w` of an `author` runtime `m` takes its
/// poster from: the value of the option `m` declares in the `time` format,
/// when the widget gives one (`video@1`'s `at=`).
pub fn poster_moment(w: &Widget, m: &RuntimeManifest) -> Option<f64> {
    if m.poster != PosterStrategy::Author {
        return None;
    }
    let key = params::option_in(m, OptionFormat::Time)?;
    let o = w.options.iter().find(|o| o.key == key)?;
    params::seconds(key, &o.value).ok()
}

/// Whether the app renders widget `w`'s poster from runtime `m` when the
/// document gives none: `m` renders its posters, or `w` names a
/// [moment](poster_moment) of its media.
pub fn renders_poster(w: &Widget, m: &RuntimeManifest) -> bool {
    m.poster == PosterStrategy::Render || poster_moment(w, m).is_some()
}

/// Why widget `w` of runtime `reference` (manifest `m`) has nothing to
/// render, when it has nothing.
fn unrendered(w: &Widget, reference: &str, m: &RuntimeManifest) -> Result<(), String> {
    let id = &w.id;
    match m.poster {
        PosterStrategy::Render => Ok(()),
        PosterStrategy::Crop => Err(format!(
            "widget {id}: {reference} posters are cropped from the PDF, nothing to render"
        )),
        PosterStrategy::Author if poster_moment(w, m).is_some() => Ok(()),
        PosterStrategy::Author => {
            let or = params::option_in(m, OptionFormat::Time)
                .map(|k| format!(" or {k}="))
                .unwrap_or_default();
            Err(format!(
                "widget {id}: {reference} posters come from the document; give it poster={or}"
            ))
        }
    }
}

/// The frame a poster of widget `w` of runtime `m` renders in, and whether
/// the PNG must be exactly that size: a runtime with a size option renders
/// at that pixel size (filled in `options` when the widget gives none);
/// any other renders the widget's box, at the density its scale option
/// carries.
fn frame(
    w: &Widget,
    m: &RuntimeManifest,
    options: &mut Map<String, Value>,
) -> Result<((u32, u32), bool), String> {
    let rect_css = rect_css(w);
    if let Some(key) = params::option_in(m, OptionFormat::Size) {
        let size = match options.get(key).and_then(Value::as_str) {
            Some(s) => params::size(s).map_err(|e| format!("widget {}: {e}", w.id))?,
            None => {
                let s = (
                    clamp_side(rect_css.0 * f64::from(DEFAULT_DENSITY)),
                    clamp_side(rect_css.1 * f64::from(DEFAULT_DENSITY)),
                );
                options.insert(key.into(), format!("{}x{}", s.0, s.1).into());
                s
            }
        };
        return Ok((size, true));
    }
    if let Some(key) = params::option_in(m, OptionFormat::Scale)
        && !options.contains_key(key)
    {
        options.insert(key.into(), DEFAULT_DENSITY.into());
    }
    Ok(((clamp_side(rect_css.0), clamp_side(rect_css.1)), false))
}

/// The tokens a poster renders with: the paper's light set. Posters are
/// light in both reader modes (the pdf's picture, and what prints), so a
/// poster is rendered once, in the paper's own colours.
pub(crate) fn poster_tokens(theme: &Theme) -> Map<String, Value> {
    theme
        .tokens(Mode::Light)
        .iter()
        .map(|(k, v)| (k.clone(), Value::from(v.as_str())))
        .collect()
}

fn clamp_side(v: f64) -> u32 {
    // necro-allow rust/lossy-cast: float-to-int `as` saturates (NaN to 0), then clamped to MIN_SIDE..=MAX_SIDE
    (v.round() as u32).clamp(params::MIN_SIDE, params::MAX_SIDE)
}

/// One source read: its role key, the widget's record of it, its bytes.
type SourceRead = (String, WidgetSource, Vec<u8>);

/// A built-in widget's sources bound as the export binds them, under their
/// role keys, read from inside the project (paths are relative to the main
/// file's folder).
pub(crate) fn read_sources(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    w: &Widget,
) -> Result<Vec<SourceRead>, String> {
    let b = w
        .kind
        .builtin()
        .ok_or_else(|| format!("widget {}: only a built-in's sources are read here", w.id))?;
    crate::runtimes::bind(w, &b.manifest)?
        .sources
        .into_iter()
        .map(|(key, s)| {
            let bytes = read_source(cx, root_id, main_rel, w, &s)?;
            Ok((key, s, bytes))
        })
        .collect()
}

/// One bound source's bytes, read from inside the project.
fn read_source(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    w: &Widget,
    s: &WidgetSource,
) -> Result<Vec<u8>, String> {
    let main_dir = crate::fs::main_dir(main_rel);
    let path = crate::fs::resolve_in(cx, root_id, main_dir.join(&s.path).as_str())
        .map_err(|e| format!("widget {}: {}: {e}", w.id, s.path))?;
    std::fs::read(&path).map_err(|e| format!("widget {}: cannot read {}: {e}", w.id, s.path))
}

/// The `init` record of one source: its file name, mime type and sha256.
fn source_meta(key: &str, s: &WidgetSource, bytes: &[u8]) -> SourceMeta {
    let p = Path::new(s.path.as_str());
    let name = p
        .file_name()
        .map_or_else(|| key.to_string(), |n| n.to_string_lossy().into_owned());
    let ext = p
        .extension()
        .map(|e| e.to_string_lossy().into_owned())
        .unwrap_or_default();
    SourceMeta {
        name,
        mime: fold::mime_for(&ext).to_string(),
        sha256: sha_of(bytes),
    }
}

/// The jobs that render widget `w`'s poster under cache `key`: one render,
/// or a custom proposal's light and dark pair. A custom widget's jobs run
/// `judged`, the snapshot of its runtime the caller judged approved, and
/// never read the runtime folder again.
pub(crate) fn jobs(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    paper: (&Widget, &Theme),
    key: &str,
    judged: Option<&RuntimeSnapshot>,
) -> Result<Vec<PosterJob>, String> {
    let (w, theme) = paper;
    let id = &w.id;
    let b = match (w.kind, judged) {
        (WidgetType::Custom, Some(snap)) => {
            return custom_jobs(cx, root_id, main_rel, paper, key, snap);
        }
        (WidgetType::Custom, None) => {
            return Err(format!(
                "widget {id}: a custom widget renders only from its approved runtime"
            ));
        }
        (WidgetType::Builtin(b), _) => b,
    };
    unrendered(w, b.reference, &b.manifest)?;
    let runtime = w.runtime.as_deref().unwrap_or("");
    let host = crate::builtins::host(runtime)
        .ok_or_else(|| format!("widget {id}: no {runtime} runtime in this build"))?;
    let document = fold::with_policy(host, &fold::widget_policy(None));
    let document = match crate::builtins::by_ref(runtime) {
        Some(b) => with_kit(&document, &b.manifest).map_err(|e| format!("widget {id}: {e}"))?,
        None => document,
    };

    let mut sources = Vec::new();
    let mut meta = BTreeMap::new();
    for (key, s, bytes) in read_sources(cx, root_id, main_rel, w)? {
        meta.insert(key.clone(), source_meta(&key, &s, &bytes));
        sources.push((key, bytes));
    }

    // Bound as the export binds it: typed, defaulted, PDF-only keys left out.
    let mut options = crate::runtimes::bind(w, &b.manifest)?.options;
    let (size, exact) = frame(w, &b.manifest, &mut options)?;

    Ok(vec![PosterJob {
        widget: id.clone(),
        key: key.to_string(),
        document,
        init: init(w, runtime, options, meta, theme, Mode::Light),
        sources,
        size,
        exact,
        moment: poster_moment(w, &b.manifest),
        pair: None,
        bridge: PosterBridge::Required,
        timeout_ms: DEFAULT_TIMEOUT_MS,
    }])
}

/// `doc` with the kit modules runtime `m` lists spliced in, as the reader
/// splices them at mount.
fn with_kit(doc: &str, m: &crate::runtimes::RuntimeManifest) -> Result<String, String> {
    match &m.kit {
        Some(k) => Ok(crate::kit::splice(
            doc,
            &crate::kit::KitSet::embedded().resolve(&k.modules)?,
        )),
        None => Ok(doc.to_string()),
    }
}

/// The widget's box in CSS pixels.
fn rect_css(w: &Widget) -> (f64, f64) {
    (
        (w.rect.x1 - w.rect.x0) * CSS_PER_PT,
        (w.rect.y1 - w.rect.y0) * CSS_PER_PT,
    )
}

/// The bridge `init` message (docs/RUNTIMES.md, Bridge messages): what a
/// widget frame gets once it sends `ready`. The poster child sends it in
/// protocol 1; the reader page adds each source's bytes and, in protocol 2,
/// the params and selections the widget binds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BridgeInit {
    #[serde(rename = "type")]
    pub kind: InitType,
    #[ts(type = "1 | 2")]
    pub protocol: u8,
    pub widget_id: String,
    pub runtime: String,
    pub alt: String,
    /// The runtime's options, typed and defaulted.
    #[ts(type = "Record<string, unknown>")]
    pub options: Map<String, Value>,
    pub theme: InitTheme,
    /// Each source by role.
    pub sources: BTreeMap<String, SourceMeta>,
    /// Protocol 2: the document params the widget binds, by local name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub params: Option<BTreeMap<String, BoundParam>>,
    /// Protocol 2: the document selections the widget binds, by local name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub selections: Option<BTreeMap<String, BoundSelection>>,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS,
)]
pub enum InitType {
    #[serde(rename = "init")]
    Init,
}

/// The colour mode a widget renders in and its theme's tokens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct InitTheme {
    pub mode: Mode,
    pub tokens: BTreeMap<String, String>,
}

/// One source as `init` names it; its bytes travel beside it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct SourceMeta {
    pub name: String,
    pub mime: String,
    pub sha256: String,
}

/// One document param as a widget binds it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct BoundParam {
    #[ts(type = "string | number | boolean")]
    pub value: Value,
    /// Whether this widget owns the param and may set it.
    pub writable: bool,
    #[serde(rename = "type")]
    pub kind: crate::runtimes::OptionType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub minimum: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub maximum: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub step: Option<f64>,
    #[serde(rename = "enum", default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub choices: Option<Vec<String>>,
}

/// One document selection as a widget binds it: a set of keys, a
/// `[low, high]` range, or null when nothing is selected.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct BoundSelection {
    pub kind: crate::runtimes::SelectionKind,
    #[ts(type = "(string | number)[] | null")]
    pub value: Value,
}

/// The bridge `init` body for widget `w`, in one colour mode of its theme
/// (the widget's own plate, when it names one).
fn init(
    w: &Widget,
    runtime: &str,
    options: Map<String, Value>,
    sources: BTreeMap<String, SourceMeta>,
    theme: &Theme,
    mode: Mode,
) -> BridgeInit {
    BridgeInit {
        kind: InitType::Init,
        protocol: 1,
        widget_id: w.id.clone(),
        runtime: runtime.to_string(),
        alt: w.alt.clone(),
        options,
        theme: InitTheme {
            mode,
            tokens: w.theme_for(theme).tokens(mode).clone(),
        },
        sources,
        params: None,
        selections: None,
    }
}

/// A custom widget's proposal jobs, from the judged snapshot: its files
/// folded exactly as the export folds them, rendered once per colour mode
/// (an html folder's code owes the theme nothing: it renders once).
fn custom_jobs(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    paper: (&Widget, &Theme),
    key: &str,
    snap: &RuntimeSnapshot,
) -> Result<Vec<PosterJob>, String> {
    let (w, theme) = paper;
    let id = &w.id;
    let reference = w.runtime.clone().unwrap_or_default();
    let manifest = snap.manifest.as_ref().ok_or_else(|| {
        let reason = snap.invalid.as_deref().unwrap_or("it is not valid");
        let reason = reason
            .strip_prefix(&format!("runtime {reference}: "))
            .unwrap_or(reason);
        format!("widget {id}: runtime {reference} is invalid ({reason})")
    })?;
    unrendered(w, &reference, manifest)?;
    let bound = crate::runtimes::bind(w, manifest).map_err(|e| format!("widget {id}: {e}"))?;
    let mut options = bound.options;
    let (size, exact) = frame(w, manifest, &mut options)?;
    let moment = poster_moment(w, manifest);
    let mut sources = Vec::new();
    let mut meta = BTreeMap::new();
    for (role, s) in &bound.sources {
        let bytes = read_source(cx, root_id, main_rel, w, s)?;
        meta.insert(role.clone(), source_meta(role, s, &bytes));
        sources.push((role.clone(), bytes));
    }
    // With the widget policy an export gives it.
    let fold_input: BTreeMap<String, Vec<u8>> = snap
        .files
        .iter()
        .filter(|(path, _)| !crate::runtimes::is_package_metadata(path))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let folded = fold::fold_bundle(&fold_input, &fold::widget_policy(None))
        .map_err(|e| format!("widget {id}: runtime {reference}: {e}"))?;
    let document = with_kit(&folded.html, manifest)
        .map_err(|e| format!("widget {id}: runtime {reference}: {e}"))?;
    let html_folder = crate::runtimes::html_folder(&reference).is_some();
    let bridge = if html_folder {
        PosterBridge::Optional
    } else {
        PosterBridge::Required
    };
    let job = |init: BridgeInit, pair: Option<Mode>| PosterJob {
        widget: id.clone(),
        key: key.to_string(),
        document: document.clone(),
        init,
        sources: sources.clone(),
        size,
        exact,
        moment,
        pair,
        bridge,
        timeout_ms: CUSTOM_TIMEOUT_MS,
    };
    let light = init(
        w,
        &reference,
        options.clone(),
        meta.clone(),
        theme,
        Mode::Light,
    );
    // A frame of the media is the same in both modes: one render.
    if html_folder || moment.is_some() {
        return Ok(vec![job(light, None)]);
    }
    // The theme probe: the paper's dark set, never the widget's plate (a
    // plate is the same in both modes, so the pair would match and the
    // proposal would be refused).
    let unplated = Widget {
        plate: None,
        ..w.clone()
    };
    let dark = init(&unplated, &reference, options, meta, theme, Mode::Dark);
    Ok(vec![
        job(light, Some(Mode::Light)),
        job(dark, Some(Mode::Dark)),
    ])
}

/// Width and height from a PNG's IHDR, or None when it is not a PNG.
pub fn png_size(b: &[u8]) -> Option<(u32, u32)> {
    const SIG: &[u8] = b"\x89PNG\r\n\x1a\n";
    if b.len() < 24 || &b[..8] != SIG || &b[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes(b[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(b[20..24].try_into().ok()?);
    (w > 0 && h > 0).then_some((w, h))
}

impl PosterJob {
    /// Checks the PNG the child rendered for this job and returns its size:
    /// a PNG under 8 MiB, of exactly the job's size when it fixes one. A
    /// pair half must also be within 4096 pixels a side with readable
    /// pixels, and neither a pair half nor a media frame may be blank.
    pub fn finish(&self, png: &[u8]) -> Result<(u32, u32), PosterError> {
        let id = &self.widget;
        let what = match self.pair {
            Some(Mode::Light) => "the light snapshot",
            Some(Mode::Dark) => "the dark snapshot",
            None => "the snapshot",
        };
        let invalid = |m: String| PosterError::new(PosterCause::Invalid, m);
        let blank = |m: String| PosterError::new(PosterCause::Blank, m);
        if png.len() >= MAX_SNAPSHOT {
            return Err(invalid(format!("widget {id}: {what} is over 8 MiB")));
        }
        let (w, h) =
            png_size(png).ok_or_else(|| invalid(format!("widget {id}: {what} is not a PNG")))?;
        if self.exact && (w, h) != self.size {
            let (ew, eh) = self.size;
            return Err(invalid(format!(
                "widget {id}: {what} is {w}x{h}, expected {ew}x{eh}"
            )));
        }
        if self.pair.is_some() {
            if w > MAX_PROPOSAL_SIDE || h > MAX_PROPOSAL_SIDE {
                return Err(invalid(format!(
                    "widget {id}: {what} is {w}x{h}: a poster side is 1 to {MAX_PROPOSAL_SIDE} pixels"
                )));
            }
            let px = decode_png(png)
                .ok_or_else(|| invalid(format!("widget {id}: {what}'s pixels cannot be read")))?
                .2;
            if is_blank(&px) {
                return Err(blank(format!("widget {id}: {what} is blank")));
            }
        }
        if self.moment.is_some() && decode_png(png).is_none_or(|(_, _, px)| is_blank(&px)) {
            // A frame read back blank (transparent, or one flat colour) is
            // a failed render, never a poster.
            return Err(blank(format!(
                "widget {id}: the media frame came back blank; try another moment, or give it poster="
            )));
        }
        Ok((w, h))
    }
}

/// Checks a custom proposal's light and dark PNGs ([`PosterJob::finish`]
/// on each) and that they differ (the runtime answers the theme). Returns
/// the light one's size: the light one is the poster.
pub fn finish_pair(
    light: &PosterJob,
    light_png: &[u8],
    dark_png: &[u8],
) -> Result<(u32, u32), PosterError> {
    let dark = PosterJob {
        pair: Some(Mode::Dark),
        ..light.clone()
    };
    let size = light.finish(light_png)?;
    dark.finish(dark_png)?;
    if decode_png(light_png) == decode_png(dark_png) {
        return Err(PosterError::new(
            PosterCause::Invalid,
            format!(
                "widget {}: its light and dark snapshots match, so it ignores the theme; no poster was written",
                light.widget
            ),
        ));
    }
    Ok(size)
}

/// A snapshot's pixels as RGB triples, or None when it is not a plain
/// non-interlaced 8-bit PNG (what a canvas snapshot is).
fn decode_png(b: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    use png::{BitDepth, ColorType};
    let mut read = png::Decoder::new(std::io::Cursor::new(b))
        .read_info()
        .ok()?;
    let info = read.info();
    if info.interlaced || info.bit_depth != BitDepth::Eight {
        return None;
    }
    let (w, h) = (info.width, info.height);
    let channels = match info.color_type {
        ColorType::Rgb => 3,
        ColorType::Rgba => 4,
        ColorType::Grayscale => 1,
        ColorType::GrayscaleAlpha => 2,
        _ => return None,
    };
    let size = read.output_buffer_size()?;
    let mut buf = vec![0u8; size];
    read.next_frame(&mut buf).ok()?;
    if buf.len() != w as usize * h as usize * channels {
        return None;
    }
    let rgb = match channels {
        3 => buf,
        4 => buf
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect(),
        1 => buf.iter().flat_map(|v| [*v, *v, *v]).collect(),
        _ => buf
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[0], p[0]])
            .collect(),
    };
    Some((w, h, rgb))
}

/// Whether every pixel is the same colour: an unpainted canvas.
fn is_blank(px: &[u8]) -> bool {
    let Some(first) = px.as_chunks::<3>().0.first() else {
        return true;
    };
    px.as_chunks::<3>().0.iter().all(|p| p == first)
}

pub mod cache;

#[cfg(test)]
mod tests;
