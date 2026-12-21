//! One compiled main file as a [`Paper`]: the sidecar
//! `maleficium-interactive.sty` leaves in the outdir (each widget, the live
//! equations, the theme, the reader flags and head), parsed once and joined
//! with the named annotations in the compiled PDF (where each widget
//! sits). Neither half is trusted alone: an id on one side only means the
//! pair is stale or broken, and that is an error, never a shorter list.
//!
//! Annotations live in object streams, so they are read through the PDF
//! parser (which decompresses them), never by scanning bytes.

use crate::Core;
use typed_path::{Utf8UnixPath, Utf8UnixPathBuf};

pub mod params;
pub mod poster;

use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{Array, Dict, Rect, String as PdfString};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use ts_rs::TS;

/// The annotation name prefix the package writes: `/NM (mfw:<id>)`.
const NAME_PREFIX: &str = "mfw:";
/// The sidecar's first line: the format and its version.
const SIDECAR_HEADER: &str = "mfw 1";
/// Fields of one `widget|...` line, the tag included.
const SIDECAR_FIELDS: usize = 11;
/// The optional declaration beside an html folder's `index.html`.
pub(crate) const BUNDLE_MANIFEST: &str = "widget.json";

/// What runs a widget: a built-in runtime this build embeds
/// ([`crate::builtins`]), or a custom runtime: a package the project
/// installs (`runtimes/<name>@<major>/`) or an html folder (`html:<folder>`).
/// Written as its name (`model`, `custom`) everywhere it is serialized.
#[derive(Clone, Copy)]
pub enum WidgetType {
    Builtin(&'static crate::builtins::Builtin),
    Custom,
}

impl WidgetType {
    pub(crate) fn parse(s: &str) -> Option<Self> {
        match s {
            "custom" => Some(Self::Custom),
            _ => crate::builtins::by_name(s).map(Self::Builtin),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Builtin(b) => &b.manifest.name,
            Self::Custom => "custom",
        }
    }

    /// The embedded runtime of a built-in kind.
    pub fn builtin(self) -> Option<&'static crate::builtins::Builtin> {
        match self {
            Self::Builtin(b) => Some(b),
            _ => None,
        }
    }
}

impl std::fmt::Debug for WidgetType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

impl PartialEq for WidgetType {
    fn eq(&self, other: &Self) -> bool {
        self.name() == other.name()
    }
}

impl Eq for WidgetType {}

impl Serialize for WidgetType {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.name())
    }
}

impl<'de> Deserialize<'de> for WidgetType {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Self::parse(&s)
            .ok_or_else(|| serde::de::Error::custom(format!("unknown widget type `{s}`")))
    }
}

/// The kinds as a closed list, built-ins first, as the schema has always
/// listed them.
impl schemars::JsonSchema for WidgetType {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "WidgetType".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let mut names: Vec<&str> = crate::builtins::all()
            .iter()
            .map(|b| b.manifest.name.as_str())
            .collect();
        names.push("custom");
        schemars::json_schema!({ "type": "string", "enum": names })
    }
}

/// [`WidgetType`] as TypeScript sees it: a string, since the kinds come
/// from the registry, not the type system.
#[derive(TS)]
#[ts(rename = "WidgetType")]
pub struct WidgetTypeName(
    #[expect(dead_code, reason = "only ts-rs reads it, to emit the type")] String,
);

/// An axis-aligned rectangle in PDF user units, origin bottom-left,
/// `x0 < x1` and `y0 < y1`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, schemars::JsonSchema, TS)]
pub struct WidgetRect {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

/// A runtime input: its role (`model`, `video`, `data`, `spec`, `bundle`)
/// and the path the document gave, relative to the main file's folder. A
/// role can repeat (a chart's data files).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, TS)]
pub struct WidgetSource {
    pub role: String,
    #[schemars(with = "String")]
    #[ts(as = "String")]
    pub path: Utf8UnixPathBuf,
}

/// A runtime option as the document gave it (`height` in pt, `pdfrows`,
/// `remote`, `sha256`). Options left empty are not listed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, TS)]
pub struct WidgetOption {
    pub key: String,
    pub value: String,
}

/// A document param or selection the widget binds (`bind={<local>=<param>}`)
/// under its own local name: it exports `local` as `param` when `local` is
/// one of its runtime's params, shares selection `param` when `local` is one
/// of its runtime's selections, and follows param `param` otherwise.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, TS)]
pub struct WidgetBind {
    pub local: String,
    pub param: String,
}

/// Extra origins a runtime declares it needs, as `runtime.json` and an html
/// folder's `widget.json` write them (an html folder's widget may also give
/// frame and resource origins as macro options). A host renders these into
/// that runtime's policy only; they are part of the approval digest, so
/// they widen nothing the user has not approved.
#[derive(
    Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, TS,
)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct WidgetCsp {
    pub connect_domains: Vec<String>,
    pub resource_domains: Vec<String>,
    pub frame_domains: Vec<String>,
}

impl WidgetCsp {
    pub(crate) fn is_empty(&self) -> bool {
        self.connect_domains.is_empty()
            && self.resource_domains.is_empty()
            && self.frame_domains.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct Widget {
    pub id: String,
    #[serde(rename = "type")]
    #[ts(rename = "type", as = "WidgetTypeName")]
    pub kind: WidgetType,
    /// Runtime and major version: built-in (`model@1`) or, for `custom`,
    /// the project's `<name>@<major>` or an html folder's `html:<folder>`
    /// (root-relative).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub runtime: Option<String>,
    /// LaTeX label of the enclosing float; absent when the macro sat before
    /// the caption (recorded empty rather than guessed).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub label: Option<String>,
    /// The float's rendered number, absent with the label.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub figure: Option<String>,
    pub theme: String,
    /// Poster image path; absent for a table (the typeset rows are it).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub poster: Option<String>,
    pub sources: Vec<WidgetSource>,
    pub options: Vec<WidgetOption>,
    pub alt: String,
    /// 1-based page of the annotation.
    pub page: u32,
    pub rect: WidgetRect,
    /// The widget's own plate (`plate=`, `#RRGGBB`): its backdrop in both
    /// modes instead of the paper's. Absent: the paper's plate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub plate: Option<String>,
    /// The line the widget sat in, in points (`\linewidth` where it was
    /// placed): the reader gives an author's `width=` as this fraction of
    /// its column. Absent from older sidecars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub line_width: Option<f64>,
    /// The document params it follows; absent when none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(as = "Option<Vec<WidgetBind>>", optional)]
    pub binds: Vec<WidgetBind>,
    /// Where its macro ends in the source; app-side only.
    #[serde(skip)]
    #[schemars(skip)]
    #[ts(skip)]
    pub at: Option<WidgetAt>,
    /// The `poster=` path it gave that named no file (it was left out of
    /// the PDF); app-side only.
    #[serde(skip)]
    #[schemars(skip)]
    #[ts(skip)]
    pub lost_poster: Option<String>,
}

/// A widget's source position: the 1-based line where its macro ends, in
/// `file`, a path from the main file's folder (`None`: the main file).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WidgetAt {
    pub file: Option<Utf8UnixPathBuf>,
    pub line: u32,
}

impl Widget {
    /// The theme this widget renders with: the paper's, or with its own
    /// plate ([`crate::theme::Theme::with_plate`]).
    pub fn theme_for(&self, paper: &crate::theme::Theme) -> crate::theme::Theme {
        self.plate
            .as_deref()
            .and_then(|p| paper.with_plate(p).ok())
            .unwrap_or_else(|| paper.clone())
    }
}

/// Every widget of one compiled main file, in document order (page, then
/// top to bottom, then left to right). Empty only when the document
/// declares none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct WidgetList {
    pub widgets: Vec<Widget>,
}

fn opt(s: &str) -> Option<String> {
    (!s.is_empty()).then(|| s.to_string())
}

pub(crate) fn valid_id(id: &str) -> bool {
    let b = id.as_bytes();
    let edge = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit();
    !b.is_empty()
        && b.len() <= 63
        && edge(b[0])
        && edge(b[b.len() - 1])
        && b.iter().all(|&c| edge(c) || c == b'-')
}

/// `k=v,k=v`: every entry must carry a `=`; entries with an empty value are
/// left out. A segment without `=` is a malformed line, not something to
/// skip (a value containing a comma lands here and says so).
fn pairs(field: &str, what: &str, id: &str) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    if field.is_empty() {
        return Ok(out);
    }
    for seg in field.split(',') {
        let (k, v) = seg
            .split_once('=')
            .ok_or_else(|| format!("widget {id}: malformed {what} entry `{seg}` in the sidecar"))?;
        if k.is_empty() {
            return Err(format!("widget {id}: empty {what} key in the sidecar"));
        }
        if !v.is_empty() {
            out.push((k.to_string(), v.to_string()));
        }
    }
    Ok(out)
}

/// A custom widget's record checked without its runtime (the widget list
/// never reads `runtime.json`): a valid runtime ref, at most one `primary`
/// source (none for an empty main argument), plain roles and plain option
/// keys. Its poster is
/// optional: an approved runtime may propose one, else the pdf shows the
/// mapped auto-poster or a placeholder.
fn check_custom(r: &Widget) -> Result<(), String> {
    let id = &r.id;
    let fail = |e: String| Err(format!("widget {id}: {e}"));
    let Some(runtime) = &r.runtime else {
        return fail("a custom widget records no runtime".to_string());
    };
    if !crate::runtimes::valid_ref(runtime) && crate::runtimes::html_folder(runtime).is_none() {
        return fail(format!(
            "runtime `{runtime}` is not <name>@<major> (or names a reserved runtime)"
        ));
    }
    // Other roles may repeat when the runtime says so: bind checks them.
    let mut primaries = 0;
    for s in &r.sources {
        if s.role == crate::runtimes::PRIMARY {
            primaries += 1;
        } else if !crate::runtimes::valid_role(&s.role) {
            return fail(format!("source role `{}` is not a plain word", s.role));
        }
    }
    // None when the main argument is empty: a runtime with no sources.
    if primaries > 1 {
        return fail("source role `primary` is given twice".to_string());
    }
    if let Some(o) = r
        .options
        .iter()
        .find(|o| !crate::runtimes::valid_option_key(&o.key))
    {
        return fail(format!("option key `{}` is not a plain word", o.key));
    }
    Ok(())
}

/// Where the reader puts the contents list (`paper.reader.contents`).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, TS,
)]
#[serde(rename_all = "lowercase")]
pub enum Contents {
    /// Beside the text when `<main>` has room, in the text after the
    /// abstract otherwise.
    #[default]
    Left,
    /// Like `Left`, but the text keeps the centre of `<main>` and the list
    /// hangs in the margin to its left.
    Margin,
    /// In the text, under the title block and before the abstract.
    Top,
    /// In the text, after the abstract.
    Inline,
    /// No contents list: the nav is not emitted.
    Off,
}

/// The article column width (`paper.reader.measure`): closed tokens only,
/// so no author string ever reaches CSS. `Default` is the theme's
/// `--m-measure` (`68ch`) and needs no override.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, TS,
)]
#[serde(rename_all = "lowercase")]
pub enum Measure {
    Narrow,
    #[default]
    Default,
    Wide,
    /// The whole window, less the page gutters.
    Full,
}

impl Measure {
    /// The sidecar and manifest token: its serde name.
    pub fn token(self) -> String {
        match serde_json::to_value(self) {
            Ok(serde_json::Value::String(t)) => t,
            _ => String::new(),
        }
    }

    /// The `--m-measure` override the reader page writes for the token, or
    /// `None` when the theme's own value (`68ch`) is the default.
    pub fn width(self) -> Option<&'static str> {
        match self {
            Measure::Narrow => Some("56ch"),
            Measure::Default => None,
            Measure::Wide => Some("80ch"),
            Measure::Full => Some("100%"),
        }
    }
}

/// Where the reader offers the PDF as a download (`paper.reader.pdfLink`).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, TS,
)]
#[serde(rename_all = "lowercase")]
pub enum PdfLink {
    /// No link: a single-file page carries no PDF at all.
    #[default]
    Off,
    /// Under the title block, before the abstract and a top contents list.
    Top,
    /// Ending the article, just before the colophon.
    End,
}

/// The reader setting a sidecar token names, by its serde name.
fn from_token<T: serde::de::DeserializeOwned>(token: &str) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(token.to_string())).ok()
}

/// The document's reader settings, from its `reader|` lines.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReaderFlags {
    pub contents: Contents,
    pub measure: Measure,
    pub pdf_link: PdfLink,
}

/// The reader page's head as the document gives it, from its `meta|`
/// lines: the description as plain text, the others as TeX wrote them,
/// each absent when not given.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Meta {
    pub description: Option<String>,
    pub language: Option<String>,
    pub canonical: Option<String>,
}

/// One compiled paper: its sidecar, parsed once, joined with the named
/// annotations of its pdf.
#[derive(Debug, Clone, PartialEq)]
pub struct Paper {
    /// In document (sidecar) order.
    pub widgets: Vec<Widget>,
    pub equations: Vec<crate::liveeq::Equation>,
    pub params: Vec<crate::liveeq::Param>,
    /// The recorded theme, or [`Theme::house`](crate::theme::Theme::house)
    /// when the sidecar records none.
    pub theme: crate::theme::Theme,
    pub reader: ReaderFlags,
    pub meta: Meta,
    /// The `\graphicspath` directories in force at the end of the
    /// document, as written, in order.
    pub graphics_paths: Vec<String>,
    /// Each widget's record as the package wrote it, runtime, sources and
    /// options joined by `|`, by id: the guard a poster map entry carries,
    /// so the package uses a cached poster only for the exact record it was
    /// rendered from.
    pub guards: BTreeMap<String, String>,
}

impl Paper {
    /// Parses a `<jobname>.mfw` sidecar and joins its widgets with the
    /// `/NM (mfw:<id>)` annotations of `pdf`: an id on one side only is an
    /// error. Without a pdf the widgets keep page 0 and an empty rect.
    pub fn parse(text: &str, pdf: Option<Vec<u8>>) -> Result<Paper, String> {
        let mut paper = parse_sidecar(text)?;
        if let Some(pdf) = pdf {
            place(&mut paper.widgets, marks(pdf)?)?;
        }
        Ok(paper)
    }

    /// The widgets in reading order: page, then top to bottom, then left
    /// to right.
    pub fn list(&self) -> WidgetList {
        let mut widgets = self.widgets.clone();
        widgets.sort_by(|a, b| {
            a.page
                .cmp(&b.page)
                .then(b.rect.y1.total_cmp(&a.rect.y1))
                .then(a.rect.x0.total_cmp(&b.rect.x0))
        });
        WidgetList { widgets }
    }
}

fn parse_sidecar(text: &str) -> Result<Paper, String> {
    let mut lines = text.lines();
    match lines.next() {
        Some(SIDECAR_HEADER) => {}
        other => {
            return Err(format!(
                "unsupported widget sidecar: expected `{SIDECAR_HEADER}`, found `{}`",
                other.unwrap_or("")
            ));
        }
    }
    let mut out: Vec<Widget> = Vec::new();
    let mut equations = Vec::new();
    let mut params = Vec::new();
    let mut theme = crate::theme::Lines::default();
    let mut style: Option<String> = None;
    let mut reader = ReaderFlags::default();
    let mut meta = Meta::default();
    let mut graphics_paths = Vec::new();
    let mut guards = BTreeMap::new();
    for (n, line) in lines.enumerate() {
        let n = n + 2;
        if line.trim().is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split('|').collect();
        if crate::liveeq::is_record(f[0]) {
            crate::liveeq::add_record(&mut equations, &mut params, n, line)?;
            continue;
        }
        if f[0] == "theme" {
            theme.add(n, &f[1..])?;
            continue;
        }
        if f[0] == "reader" {
            // `reader|<contents|measure|pdflink>|<token>`.
            let bad = || {
                format!(
                    "widget sidecar line {n}: a reader record names contents, measure or pdflink and its value"
                )
            };
            let value = f.get(2).filter(|_| f.len() == 3).ok_or_else(bad)?;
            match f[1] {
                "contents" => {
                    reader.contents = from_token(value).ok_or_else(bad)?;
                }
                "measure" => {
                    reader.measure = from_token(value).ok_or_else(bad)?;
                }
                "pdflink" => {
                    reader.pdf_link = from_token(value).ok_or_else(bad)?;
                }
                _ => return Err(bad()),
            }
            continue;
        }
        if f[0] == "meta" {
            // `meta|<key>|<value>`: the value as TeX wrote it, `|` and all;
            // `\detokenize` doubles a `#`, so `##` reads as one.
            let mut kv = line.splitn(3, '|').skip(1);
            let slot = match kv.next() {
                Some("description") => &mut meta.description,
                Some("language") => &mut meta.language,
                Some("canonical") => &mut meta.canonical,
                _ => {
                    return Err(format!(
                        "widget sidecar line {n}: a meta record names description, language or canonical"
                    ));
                }
            };
            *slot = kv.next().map(|v| v.replace("##", "#"));
            continue;
        }
        if let Some(dir) = line.strip_prefix("graphics|") {
            // `graphics|<dir>`: one `\graphicspath` entry, `|` and all.
            graphics_paths.push(dir.to_string());
            continue;
        }
        if f[0] == "plate" {
            // `plate|<id>|#RRGGBB`: a widget's own plate, after its widget line.
            let (Some(id), Some(hex)) = (f.get(1), f.get(2)) else {
                return Err(format!(
                    "widget sidecar line {n}: a plate record names a widget and a colour"
                ));
            };
            let ok = f.len() == 3
                && hex.len() == 7
                && hex.starts_with('#')
                && hex[1..].chars().all(|c| c.is_ascii_hexdigit());
            if !ok {
                return Err(format!(
                    "widget sidecar line {n}: plate `{hex}` is not #RRGGBB"
                ));
            }
            let r = out.iter_mut().find(|r| r.id == *id).ok_or_else(|| {
                format!("widget sidecar line {n}: plate for unknown widget `{id}`")
            })?;
            r.plate = Some(hex.to_ascii_uppercase());
            continue;
        }
        if f[0] == "bind" {
            // `bind|<id>|<local>|<param>`: a document param the widget
            // follows, exports when `local` is one of its runtime's params,
            // or a selection it shares when `local` is one of its
            // selections, after its widget line. Which, and who owns
            // `param`, is settled at export, where the runtimes are read.
            if f.len() != 4 {
                return Err(format!(
                    "widget sidecar line {n}: a bind record names a widget, a local name and a param"
                ));
            }
            let (id, local, param) = (f[1], f[2], f[3]);
            if !crate::liveeq::valid_document_name(param) {
                return Err(format!(
                    "widget {id}: binds `{param}`, which is not a document param name"
                ));
            }
            if !crate::runtimes::valid_option_key(local) {
                return Err(format!(
                    "widget {id}: bind local name `{local}` is not a plain word"
                ));
            }
            let r = out.iter_mut().find(|r| r.id == id).ok_or_else(|| {
                format!("widget sidecar line {n}: bind for unknown widget `{id}`")
            })?;
            if r.binds.iter().any(|b| b.local == local) {
                return Err(format!("widget {id}: binds `{local}` twice"));
            }
            r.binds.push(WidgetBind {
                local: local.to_string(),
                param: param.to_string(),
            });
            continue;
        }
        if f[0] == "line" {
            // `line|<id>|<N>pt`: the \linewidth where the widget sat, after
            // its widget line.
            let (Some(id), Some(len)) = (f.get(1), f.get(2)) else {
                return Err(format!(
                    "widget sidecar line {n}: a line record names a widget and a length"
                ));
            };
            let pt = len
                .strip_suffix("pt")
                .and_then(|v| v.parse::<f64>().ok())
                .filter(|v| v.is_finite() && *v > 0.0);
            let Some(pt) = pt.filter(|_| f.len() == 3) else {
                return Err(format!(
                    "widget sidecar line {n}: line width `{len}` is not a length in pt"
                ));
            };
            let r = out.iter_mut().find(|r| r.id == *id).ok_or_else(|| {
                format!("widget sidecar line {n}: line width for unknown widget `{id}`")
            })?;
            r.line_width = Some(pt);
            continue;
        }
        if f[0] == "at" {
            // `at|<id>|<line>|<file>`: where the widget's macro ends, after
            // its widget line; the file is the rest of the record, empty for
            // the main file.
            let mut r = line.splitn(4, '|').skip(1);
            let (Some(id), Some(at), Some(file)) = (r.next(), r.next(), r.next()) else {
                return Err(format!(
                    "widget sidecar line {n}: an at record names a widget, a line and a file"
                ));
            };
            let Ok(at) = at.parse::<u32>() else {
                return Err(format!(
                    "widget sidecar line {n}: `{at}` is not a line number"
                ));
            };
            let r = out.iter_mut().find(|r| r.id == id).ok_or_else(|| {
                format!("widget sidecar line {n}: position of unknown widget `{id}`")
            })?;
            r.at = Some(WidgetAt {
                file: opt(file).map(Utf8UnixPathBuf::from),
                line: at,
            });
            continue;
        }
        if f[0] == "noposter" {
            // `noposter|<id>|<path>`: a poster= that named no file, after its
            // widget line; the path is the rest of the record.
            let mut r = line.splitn(3, '|').skip(1);
            let (Some(id), Some(path)) = (r.next(), r.next()) else {
                return Err(format!(
                    "widget sidecar line {n}: a noposter record names a widget and a path"
                ));
            };
            let r = out.iter_mut().find(|r| r.id == id).ok_or_else(|| {
                format!("widget sidecar line {n}: lost poster of unknown widget `{id}`")
            })?;
            r.lost_poster = Some(path.to_string());
            continue;
        }
        if f[0] == "float" {
            // `float|<id>|<label>|<figure>`: the float's \label came after the
            // widget (image, then caption), so its widget line recorded them
            // empty. Fills only what is still empty.
            let (Some(id), Some(label), Some(figure)) = (f.get(1), f.get(2), f.get(3)) else {
                return Err(format!(
                    "widget sidecar line {n}: a float record names a widget, a label and a figure"
                ));
            };
            if f.len() != 4 {
                return Err(format!(
                    "widget sidecar line {n}: a float record names a widget, a label and a figure"
                ));
            }
            let r = out.iter_mut().find(|r| r.id == *id).ok_or_else(|| {
                format!("widget sidecar line {n}: float for unknown widget `{id}`")
            })?;
            if r.label.is_none() {
                r.label = opt(label);
            }
            if r.figure.is_none() {
                r.figure = opt(figure);
            }
            continue;
        }
        if f[0] == "style" {
            // `style|<path>`: the author's reader stylesheet. The path is
            // only recorded here; the exporter confines and checks it.
            let path = f.get(1).copied().unwrap_or("").trim();
            if f.len() != 2 || path.is_empty() {
                return Err(format!(
                    "widget sidecar line {n}: a style record names one file"
                ));
            }
            style = Some(path.to_string());
            continue;
        }
        if f[0] != "widget" {
            return Err(format!(
                "widget sidecar line {n}: unknown record `{}`",
                f[0]
            ));
        }
        if f.len() != SIDECAR_FIELDS {
            return Err(format!(
                "widget sidecar line {n}: {} fields, expected {SIDECAR_FIELDS}",
                f.len()
            ));
        }
        let id = f[1];
        if !valid_id(id) {
            return Err(format!("widget sidecar line {n}: invalid id `{id}`"));
        }
        if out.iter().any(|r| r.id == id) {
            return Err(format!("widget sidecar line {n}: duplicate id `{id}`"));
        }
        let mut kind = WidgetType::parse(f[2])
            .ok_or_else(|| format!("widget {id}: unknown type `{}` in the sidecar", f[2]))?;
        let html = kind == WidgetType::Custom && crate::runtimes::html_folder(f[3]).is_some();
        // A built-in the package has no hook for is recorded as custom with
        // its ref and its main file as primary: it is that built-in, and
        // primary is its primary role.
        let unhooked = match kind {
            WidgetType::Custom => crate::builtins::by_ref(f[3]),
            _ => None,
        };
        if let Some(b) = unhooked {
            kind = WidgetType::Builtin(b);
        }
        guards.insert(id.to_string(), format!("{}|{}|{}", f[3], f[8], f[9]));
        let record = Widget {
            id: id.to_string(),
            kind,
            runtime: opt(f[3]),
            label: opt(f[4]),
            figure: opt(f[5]),
            theme: f[6].to_string(),
            poster: opt(f[7]),
            sources: pairs(f[8], "source", id)?
                .into_iter()
                .map(|(role, path)| match unhooked {
                    Some(b) if role == crate::runtimes::PRIMARY => WidgetSource {
                        role: b.manifest.primary_role().to_string(),
                        path: Utf8UnixPathBuf::from(path),
                    },
                    _ => WidgetSource {
                        role,
                        path: Utf8UnixPathBuf::from(path),
                    },
                })
                .collect(),
            options: pairs(f[9], "option", id)?
                .into_iter()
                .map(|(key, value)| {
                    params::canonical(kind, html, &key, &value)
                        .map(|value| WidgetOption { key, value })
                        .map_err(|e| format!("widget {id}: {e}"))
                })
                .collect::<Result<_, _>>()?,
            alt: f[10].to_string(),
            page: 0,
            rect: WidgetRect {
                x0: 0.0,
                y0: 0.0,
                x1: 0.0,
                y1: 0.0,
            },
            plate: None,
            line_width: None,
            binds: Vec::new(),
            at: None,
            lost_poster: None,
        };
        if kind == WidgetType::Custom {
            check_custom(&record)?;
        }
        // A built-in's options are checked against its runtime.json here,
        // so an undeclared or mistyped one fails the widget list, not only
        // the export.
        if let Some(b) = kind.builtin() {
            crate::runtimes::bind_options(b.reference, &b.manifest, &record.options)
                .map_err(|e| format!("widget {id}: {e}"))?;
        }
        out.push(record);
    }
    let mut theme = theme.finish()?.unwrap_or_else(crate::theme::Theme::house);
    theme.style = style;
    let ids: Vec<&str> = out.iter().map(|r| r.id.as_str()).collect();
    crate::liveeq::check_all(&equations, &ids)?;
    Ok(Paper {
        widgets: out,
        equations,
        params,
        theme,
        reader,
        meta,
        graphics_paths,
        guards,
    })
}

/// A named annotation found on a page.
struct Mark {
    id: String,
    page: u32,
    rect: WidgetRect,
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// Every `/NM (mfw:<id>)` annotation of the PDF with its page and `/Rect`.
/// The parser resolves object streams; annotations carrying other names are
/// not ours and are left alone.
fn marks(bytes: Vec<u8>) -> Result<Vec<Mark>, String> {
    let pdf = Pdf::new(bytes).map_err(|e| format!("cannot read the pdf: {e:?}"))?;
    let mut out: Vec<Mark> = Vec::new();
    for (i, page) in pdf.pages().iter().enumerate() {
        let page_no = u32::try_from(i + 1).map_err(|_| "the pdf has too many pages".to_string())?;
        let Some(annots) = page.raw().get::<Array>("Annots") else {
            continue;
        };
        for annot in annots.iter::<Dict>() {
            let Some(name) = annot.get::<PdfString>("NM") else {
                continue;
            };
            let Some(id) = std::str::from_utf8(name.as_bytes())
                .ok()
                .and_then(|n| n.strip_prefix(NAME_PREFIX))
            else {
                continue;
            };
            let r = annot.get::<Rect>("Rect").ok_or_else(|| {
                format!("annotation {NAME_PREFIX}{id} on page {page_no} has no /Rect")
            })?;
            if out.iter().any(|m| m.id == id) {
                return Err(format!(
                    "annotation {NAME_PREFIX}{id} appears twice in the pdf"
                ));
            }
            out.push(Mark {
                id: id.to_string(),
                page: page_no,
                rect: WidgetRect {
                    x0: round3(r.x0),
                    y0: round3(r.y0),
                    x1: round3(r.x1),
                    y1: round3(r.y1),
                },
            });
        }
    }
    Ok(out)
}

/// Gives each widget the page and rect of its annotation mark.
fn place(widgets: &mut [Widget], marks: Vec<Mark>) -> Result<(), String> {
    let mut by_id: BTreeMap<String, Mark> = marks.into_iter().map(|m| (m.id.clone(), m)).collect();
    let mut missing = Vec::new();
    for w in widgets.iter_mut() {
        match by_id.remove(&w.id) {
            Some(m) => (w.page, w.rect) = (m.page, m.rect),
            None => missing.push(w.id.clone()),
        }
    }
    let orphans: Vec<String> = by_id.into_keys().collect();
    if !missing.is_empty() || !orphans.is_empty() {
        let mut parts = Vec::new();
        if !missing.is_empty() {
            parts.push(format!(
                "in the sidecar but not the pdf: {}",
                missing.join(", ")
            ));
        }
        if !orphans.is_empty() {
            parts.push(format!(
                "in the pdf but not the sidecar: {}",
                orphans.join(", ")
            ));
        }
        return Err(format!(
            "the widget sidecar and the pdf disagree ({}); recompile the document",
            parts.join("; ")
        ));
    }
    Ok(())
}

/// Where the package leaves the sidecar: `<jobname>.mfw` in the outdir.
pub(crate) fn sidecar_file(o: &crate::MainOutputs) -> std::path::PathBuf {
    o.outdir.join(format!(
        "{}.mfw",
        o.main_file.strip_suffix(".tex").unwrap_or(&o.main_file)
    ))
}

/// The widgets of `main_rel`'s last compile, in reading order (see
/// [`read`]).
pub fn widgets(cx: &Core, root_id: &str, main_rel: &Utf8UnixPath) -> Result<WidgetList, String> {
    read(cx, root_id, main_rel).map(|p| p.list())
}

/// [`widgets`] as a reader sees them: a custom widget's primary source is
/// named by the role its installed runtime declares (with what it extends),
/// not the sidecar's `primary`. A runtime that is missing or does not
/// parse keeps `primary`.
pub fn listed(cx: &Core, root_id: &str, main_rel: &Utf8UnixPath) -> Result<WidgetList, String> {
    let mut list = widgets(cx, root_id, main_rel)?;
    let users = crate::widget_approval::runtime_users(&list.widgets);
    let mut roles: BTreeMap<String, Option<String>> = BTreeMap::new();
    for w in list
        .widgets
        .iter_mut()
        .filter(|w| w.kind == WidgetType::Custom)
    {
        let Some(r) = w.runtime.as_deref() else {
            continue;
        };
        let role = roles.entry(r.to_string()).or_insert_with(|| {
            let origins = users.get(r).map(|u| u.origins.clone()).unwrap_or_default();
            crate::widget_approval::snapshot_runtime(cx, root_id, r, &origins)
                .ok()
                .and_then(|s| s.manifest)
                .map(|m| m.primary_role().to_string())
        });
        if let Some(role) = role {
            for s in w
                .sources
                .iter_mut()
                .filter(|s| s.role == crate::runtimes::PRIMARY)
            {
                s.role.clone_from(role);
            }
        }
    }
    Ok(list)
}

/// The paper of `main_rel`'s last compile, its html folders made
/// root-relative and its theme with the reader stylesheet's tokens on top
/// ([`crate::reader_style::tokens`]). Fails when the document was never
/// compiled, when the sidecar is unreadable or malformed, and when the pdf
/// carries widgets its sidecar does not (or the reverse). A compile of a
/// document without the package leaves neither sidecar nor annotations: an
/// empty paper.
pub fn read(cx: &Core, root_id: &str, main_rel: &Utf8UnixPath) -> Result<Paper, String> {
    let o = super::outputs::outputs_of(cx, root_id, main_rel)?;
    let pdf = std::fs::read(o.outdir.join(&o.pdf_name))
        .map_err(|_| format!("{main_rel} has no compiled pdf: compile it first"))?;
    let text = match std::fs::read_to_string(sidecar_file(&o)) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => SIDECAR_HEADER.to_string(),
        Err(e) => return Err(format!("{main_rel}: cannot read the widget sidecar: {e}")),
    };
    let mut paper = Paper::parse(&text, Some(pdf)).map_err(|e| format!("{main_rel}: {e}"))?;
    let main_dir_rel = crate::fs::main_dir(main_rel);
    // The reader stylesheet's tokens reach the widgets and their posters as
    // they reach the page; one the page refuses changes nothing here either.
    if let Some(style) = paper.theme.style.clone()
        && let Ok(css) = crate::reader_style::load(cx, root_id, main_dir_rel, &style)
    {
        paper.theme = paper.theme.restyled(&crate::reader_style::tokens(&css));
    }
    for w in &mut paper.widgets {
        if let Some(folder) = w.runtime.as_deref().and_then(crate::runtimes::html_folder) {
            w.runtime = Some(format!(
                "{}{}",
                crate::runtimes::HTML_PREFIX,
                html_root_relative(main_dir_rel, folder)
            ));
        }
    }
    Ok(paper)
}

/// An html folder as the document names it (relative to the main file's
/// folder) made root-relative: `.` and empty segments dropped, `..` taken
/// back. One above the root keeps its leading `..` (and the root itself is
/// `.`), for the runtime snapshot to refuse.
fn html_root_relative(main_dir: &Utf8UnixPath, folder: &str) -> String {
    let mut up = 0;
    let mut segs: Vec<&str> = Vec::new();
    for seg in main_dir.as_str().split('/').chain(folder.split('/')) {
        match seg {
            "" | "." => {}
            ".." => {
                if segs.pop().is_none() {
                    up += 1;
                }
            }
            s => segs.push(s),
        }
    }
    let path: Vec<&str> = std::iter::repeat_n("..", up).chain(segs).collect();
    if path.is_empty() {
        ".".to_string()
    } else {
        path.join("/")
    }
}

/// The bus event for one `widgets` call, shared by the adapters that log it.
pub fn event(
    main_rel: &Utf8UnixPath,
    r: &Result<WidgetList, String>,
    actor: maleficium_events::Actor,
) -> maleficium_events::BusEvent {
    use maleficium_events::{AppEvent, BusEvent, EventKind, EventScope};
    let (kind, message, event) = match r {
        Ok(l) => (
            EventKind::Success,
            format!("{} widgets in {main_rel}", l.widgets.len()),
            AppEvent::WidgetsRead {
                main: main_rel.to_string(),
                // An event's count: saturates.
                count: u32::try_from(l.widgets.len()).unwrap_or(u32::MAX),
            },
        ),
        Err(e) => (
            EventKind::Error,
            format!("widgets of {main_rel} unavailable"),
            AppEvent::WidgetsFailed {
                main: main_rel.to_owned(),
                error: e.chars().take(300).collect(),
            },
        ),
    };
    BusEvent {
        at: crate::eventlog::now_ms(),
        scope: EventScope::App,
        kind,
        actor,
        message,
        event,
    }
}

#[cfg(test)]
mod tests;
