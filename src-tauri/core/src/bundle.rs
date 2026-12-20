//! Paper bundle export: a compiled main file, its widgets and its assets
//! written as the layout of `notes/interactive-papers/2026-09-25-bundle-spec.md`
//! to a destination outside the project root.
//!
//! The export reads project files and the compiled output; it never fetches.
//! A remote asset with no local copy would need a download to be hashed, so
//! it is refused.
//!
//! Everything is read, hashed and checked before anything is written, and the
//! bundle is assembled in a sibling staging folder and moved into place, so a
//! refusal or a failure leaves no half-written destination.
//!
//! Widgets are folded into one inline document each in every profile (the
//! 2026-09-30 browser export spike): see [`fold`].
//!
//! A custom runtime widget (a package under `runtimes/<ref>/`, or an html
//! folder) exports live unless its runtime is missing, invalid or revoked;
//! then it exports as its poster with a note, and the export says why. The
//! export never asks: it judges and falls back. The browser preview runs
//! custom runtimes without the approval gate; the in-app article holds back
//! the unapproved ones for approval.

pub(crate) mod fold;
mod reader;

use crate::Core;
use crate::proc::CancelToken;
use crate::reflow;
use crate::widgets::poster::PosterSource;
use crate::widgets::{Contents, Widget, WidgetType};

pub use maleficium_events::BundleProfile;

use base64::Engine;
use maleficium_structure::patterns;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use ts_rs::TS;
use typed_path::{Utf8UnixPath, Utf8UnixPathBuf};

/// The committed manifest schema (JSON Schema 2020-12); the bundle spec
/// points here.
pub const MANIFEST_SCHEMA: &str = include_str!("../schemas/paper-bundle-2.schema.json");

/// The single-file profile warns above this many bytes unless the caller
/// configures another cap.
pub const DEFAULT_SIZE_CAP_BYTES: u64 = 50 * 1024 * 1024;

const FORMAT: &str = "maleficium-paper-bundle";
/// The manifest format this build writes: 2 binds built-ins through their
/// `runtime.json` and lists them in `runtimes`.
const FORMAT_VERSION: u32 = 2;
const CONTRACT_VERSION: u32 = 1;

/// Per-export settings: the single-file size cap, the kit and the cancel.
#[derive(Default)]
pub struct BundleOptions<'a> {
    /// Single-file warning threshold; [`DEFAULT_SIZE_CAP_BYTES`] when absent.
    pub size_cap_bytes: Option<u64>,
    /// The kit modules a runtime may list; this build's own when absent.
    pub kit: Option<&'a crate::kit::KitSet>,
    /// Kills the HTML conversion; the export then fails as cancelled.
    pub cancel: CancelToken,
}

/// What an export job writes.
#[derive(Debug, Clone, PartialEq)]
pub enum Export {
    /// A paper bundle at `dest`, outside the project.
    Bundle {
        dest: String,
        profile: BundleProfile,
        size_cap_bytes: Option<u64>,
    },
    /// The browser preview, opened in the default browser when `open`.
    Preview { open: bool },
}

impl Export {
    pub fn profile(&self) -> BundleProfile {
        match self {
            Export::Bundle { profile, .. } => *profile,
            Export::Preview { .. } => BundleProfile::SingleFile,
        }
    }

    /// Where the export writes in `root_id`'s session (checked): its jobs
    /// share this destination's slot.
    pub(crate) fn dest(&self, cx: &Core, root_id: &str) -> Result<PathBuf, String> {
        let root = crate::fs::session_root(cx, root_id)?;
        match self {
            Export::Bundle { dest, profile, .. } => {
                check_destination(cx.dirs(), &root, dest, *profile)
            }
            Export::Preview { .. } => Ok(scratch_dir(cx, &root, Gate::Preview).join("index.html")),
        }
    }

    /// Write `main_rel`'s export; `cancel` kills its conversion.
    pub(crate) fn run(
        &self,
        cx: &Core,
        root_id: &str,
        main_rel: &Utf8UnixPath,
        cancel: &CancelToken,
    ) -> Result<BundleExported, String> {
        match self {
            Export::Bundle {
                dest,
                profile,
                size_cap_bytes,
            } => export_bundle_with(
                cx,
                root_id,
                main_rel,
                dest,
                *profile,
                &BundleOptions {
                    size_cap_bytes: *size_cap_bytes,
                    cancel: cancel.clone(),
                    ..BundleOptions::default()
                },
            ),
            Export::Preview { open } => {
                let r = preview_bundle(cx, root_id, main_rel, cancel)?;
                if *open {
                    open::that_detached(&r.path)
                        .map_err(|e| format!("cannot open {} in the browser: {e}", r.path))?;
                }
                Ok(r)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, TS)]
#[serde(rename_all = "kebab-case")]
pub enum BundleWarningKind {
    /// The single-file output is larger than its cap.
    SizeCap,
    /// Files of an author bundle that nothing inlined and so cannot load.
    UnfoldedFiles,
    /// An author bundle references another origin.
    ExternalReference,
    /// Another folding limit (module imports, css `@import`, oversized file).
    FoldLimit,
    /// Paper metadata the export could not read from the source.
    Metadata,
    /// The conversion to HTML reported errors (its log, or raw TeX latexml
    /// left inline); the article was still produced.
    Conversion,
    /// The article's widget placeholders and the compile's widget sidecar
    /// disagree; the widgets are listed at the end of the article.
    WidgetJoin,
    /// A figure the article shows as a placeholder (missing, outside the
    /// main file's folder, EPS, too large).
    Figure,
    /// A custom runtime's widgets export as posters only (not installed,
    /// invalid or revoked; in the in-app article also not approved); one
    /// warning per runtime.
    Runtime,
    /// A custom widget's cached poster was rendered for an older state of
    /// its runtime: the export shows a placeholder until the next compile
    /// renders it. Never refused.
    RuntimeDigestChanged,
    /// The author's reader stylesheet was refused (a remote or escaping
    /// url(), @import, or script); the page keeps the theme alone.
    ReaderStyle,
    /// The article's live equations or document params and the sidecar
    /// disagree; those values show `?` or stay as converted, and static.
    LiveEquation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, TS)]
pub struct BundleWarning {
    pub kind: BundleWarningKind,
    pub message: String,
}

/// What an export wrote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct BundleExported {
    /// The folder written, or for single-file the file.
    pub path: String,
    pub profile: BundleProfile,
    /// Total bytes written.
    pub bytes: u64,
    pub widgets: u32,
    pub assets: u32,
    pub warnings: Vec<BundleWarning>,
}

/// One heading anchor of the in-app article, in document order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ArticleAnchor {
    pub id: String,
    pub text: String,
}

/// The in-app article: the single-file reader page's bytes (its own CSP
/// meta intact) with unapproved custom runtimes held back, plus the heading
/// anchors the editor-to-article sync scrolls to.
#[derive(Debug)]
pub struct ArticleView {
    pub html: String,
    pub anchors: Vec<ArticleAnchor>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Bundled,
    Inline,
    Remote,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Mode::Bundled => "bundled",
            Mode::Inline => "inline",
            Mode::Remote => "remote",
        }
    }
}

/// Where an asset's bytes come from at write time.
enum Bytes {
    File(PathBuf),
    Mem(Vec<u8>),
    /// A remote asset: nothing is stored.
    None,
}

struct Asset {
    mode: Mode,
    sha: String,
    bytes: u64,
    mime: String,
    ext: String,
    source: Option<Utf8UnixPathBuf>,
    url: Option<String>,
    data: Bytes,
}

impl Asset {
    fn path(&self) -> String {
        format!("assets/{}.{}", self.sha, self.ext)
    }

    fn record(&self) -> Value {
        let mut o = Map::new();
        o.insert("mode".into(), self.mode.name().into());
        match self.mode {
            Mode::Bundled => {
                o.insert("path".into(), self.path().into());
            }
            Mode::Inline => {
                o.insert("path".into(), Value::Null);
            }
            Mode::Remote => {
                o.insert("url".into(), self.url.clone().into());
            }
        }
        o.insert("sha256".into(), self.sha.clone().into());
        o.insert("bytes".into(), self.bytes.into());
        o.insert("mime".into(), self.mime.clone().into());
        if let Some(s) = &self.source {
            o.insert("source".into(), s.as_str().into());
        }
        Value::Object(o)
    }
}

/// One widget as the manifest records it, and its folded document (none
/// for a custom widget that falls back to its poster).
struct Planned {
    json: Value,
    id: String,
    doc: Option<String>,
    /// The frame origins this widget declared (empty for runtime widgets).
    frames: Vec<String>,
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

pub(crate) fn sha_of(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// The source digest: what a host compares to tell whether a frozen export
/// still matches its project. Covers the files a source zip holds (hidden
/// names, the poster cache and compile outputs left out), each as its
/// `/`-separated relative path, a NUL, its sha256 and a newline, in path
/// order; then the profile and main file, which change the output too.
pub(crate) fn source_digest(
    root: &Path,
    main_rel: &Utf8UnixPath,
    profile: BundleProfile,
) -> Result<String, String> {
    let mut h = Sha256::new();
    for rel in crate::export::walk_sources(root, false)? {
        let (sha, _) = hash_file(&root.join(&rel))?;
        h.update(format!("{rel}\0{sha}\n").as_bytes());
    }
    let profile = match profile {
        BundleProfile::Folder => "folder",
        BundleProfile::SingleFile => "single-file",
    };
    h.update(format!("profile\0{profile}\nmain\0{main_rel}\n").as_bytes());
    Ok(format!("sha256:{}", hex(&h.finalize())))
}

/// Streams a file through sha256: its digest and length.
fn hash_file(path: &Path) -> Result<(String, u64), String> {
    let mut f =
        std::fs::File::open(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut n_total = 0u64;
    loop {
        let n = f
            .read(&mut buf)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        n_total += n as u64;
    }
    Ok((hex(&h.finalize()), n_total))
}

/// A file extension safe for the `assets/<sha256>.<ext>` pattern.
fn safe_ext(path: &str) -> String {
    let ext: String = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    if ext.is_empty() {
        "bin".to_string()
    } else {
        ext
    }
}

fn truthy(v: &str) -> bool {
    matches!(v.trim().to_ascii_lowercase().as_str(), "true" | "1" | "yes")
}

fn option<'a>(w: &'a Widget, key: &str) -> Option<&'a str> {
    w.options
        .iter()
        .find(|o| o.key == key)
        .map(|o| o.value.as_str())
}

// ---- paper metadata -----------------------------------------------------

/// The text of the brace group that starts at `s[i]` (a `{`), and the index
/// after its closing brace.
fn brace_group(s: &str, i: usize) -> Option<(String, usize)> {
    let b = s.as_bytes();
    if b.get(i) != Some(&b'{') {
        return None;
    }
    let mut depth = 0usize;
    let mut j = i;
    while j < b.len() {
        match b[j] {
            b'\\' => j += 1,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some((s[i + 1..j].to_string(), j + 1));
                }
            }
            _ => {}
        }
        j += 1;
    }
    None
}

fn strip_comments(tex: &str) -> String {
    tex.lines()
        .map(|l| {
            let b = l.as_bytes();
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if b[i] == b'%' {
                    return &l[..i];
                }
                i += 1;
            }
            l
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The first `\name{...}` (with an optional `[..]`) in `tex`.
fn command_arg(tex: &str, name: &str) -> Option<String> {
    let needle = format!("\\{name}");
    let mut from = 0;
    while let Some(p) = tex[from..].find(&needle) {
        let mut i = from + p + needle.len();
        from = i;
        let next = tex[i..].chars().next();
        if next.is_some_and(|c| c.is_ascii_alphabetic()) {
            continue;
        }
        let rest = tex[i..].trim_start();
        i = tex.len() - rest.len();
        let mut j = i;
        if tex[j..].starts_with('[') {
            match tex[j..].find(']') {
                Some(e) => j += e + 1,
                None => continue,
            }
            j = tex.len() - tex[j..].trim_start().len();
        }
        if let Some((g, _)) = brace_group(tex, j) {
            return Some(g);
        }
    }
    None
}

/// Plain text of a small LaTeX fragment: footnote-like groups dropped, `\\`
/// and `~` as spaces, other commands reduced to their argument.
fn plain(s: &str) -> String {
    let mut s = s.to_string();
    for drop in ["thanks", "footnote", "label"] {
        let needle = format!("\\{drop}");
        while let Some(p) = s.find(&needle) {
            let rest = &s[p + needle.len()..];
            let off = rest.len() - rest.trim_start().len();
            match brace_group(&s, p + needle.len() + off) {
                Some((_, end)) => s.replace_range(p..end, ""),
                None => s.replace_range(p..p + needle.len(), ""),
            }
        }
    }
    let s = s.replace("\\\\", " ").replace("\\&", "&").replace('~', " ");
    let s = patterns::STARRED_COMMAND.replace_all(&s, "");
    let s: String = s.chars().filter(|c| *c != '{' && *c != '}').collect();
    words(&s)
}

/// The paper's front matter, as the converted article shows it.
struct FrontMatter {
    title: String,
    authors: Vec<(String, Vec<String>)>,
    abstract_text: Option<String>,
}

/// Runs of whitespace as one space, trimmed, without MathML's invisible
/// operators (U+2061 to U+2064).
fn words(s: &str) -> String {
    s.replace(|c| ('\u{2061}'..='\u{2064}').contains(&c), "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Title, authors and abstract of the converted article (latexml's
/// `ltx_title_document`, `ltx_creator` with its affiliations, and
/// `ltx_abstract`), notes left out. A missing title or author gets a named
/// default and a warning.
fn front_matter(html: &str, stem: &str, warnings: &mut Vec<BundleWarning>) -> FrontMatter {
    let doc = dom_query::Document::from(html);
    doc.select(".ltx_note, .ltx_pubnotes, .ltx_contact_name, .ltx_title_abstract")
        .remove();
    let mut warn = |m: String| {
        warnings.push(BundleWarning {
            kind: BundleWarningKind::Metadata,
            message: m,
        })
    };
    let title = Some(words(&doc.select(".ltx_title_document").text()))
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| {
            warn(format!(
                "the article has no title: the manifest title is the file name `{stem}`"
            ));
            stem.to_string()
        });
    let mut authors: Vec<(String, Vec<String>)> = doc
        .select(".ltx_authors .ltx_creator.ltx_role_author")
        .iter()
        .filter_map(|c| {
            let name = words(&c.select(".ltx_personname").text());
            let affiliations = c
                .select(".ltx_role_affiliation")
                .iter()
                .map(|a| words(&a.text()))
                .filter(|a| !a.is_empty())
                .collect();
            (!name.is_empty()).then_some((name, affiliations))
        })
        .collect();
    if authors.is_empty() {
        warn(
            "the article has no author: the manifest lists one author with an empty name"
                .to_string(),
        );
        authors.push((String::new(), Vec::new()));
    }
    let abstract_text =
        Some(words(&doc.select(".ltx_abstract").first().text())).filter(|a| !a.is_empty());
    FrontMatter {
        title,
        authors,
        abstract_text,
    }
}

/// A language tag as `<html lang>` takes it: a 2 or 3 letter primary
/// subtag, then subtags of 1 to 8 letters or digits.
fn language_tag(s: &str) -> bool {
    let mut parts = s.split('-');
    let primary = parts.next().unwrap_or_default();
    (2..=3).contains(&primary.len())
        && primary.bytes().all(|b| b.is_ascii_alphabetic())
        && parts.all(|p| (1..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// An absolute `http` or `https` url with a host and no whitespace.
fn canonical_url(s: &str) -> bool {
    let rest = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"));
    match rest {
        Some(r) => {
            let host = r.split(['/', '?', '#']).next().unwrap_or_default();
            !host.is_empty() && !s.chars().any(|c| c.is_whitespace() || c.is_control())
        }
        None => false,
    }
}

/// A url as written in a TeX argument: the escapes TeX needs (`\%`, `\#`,
/// `\_`, `\&`) undone, nothing else touched.
fn tex_url(s: &str) -> String {
    s.trim()
        .replace("\\%", "%")
        .replace("\\#", "#")
        .replace("\\_", "_")
        .replace("\\&", "&")
}

/// The reader page's head from the paper's meta lines: the description
/// as plain text, else the abstract; a value outside its form is dropped
/// with a warning.
fn head(
    meta: &crate::widgets::Meta,
    abstract_text: Option<&str>,
    warnings: &mut Vec<BundleWarning>,
) -> reader::Head {
    let mut warn = |m: String| {
        warnings.push(BundleWarning {
            kind: BundleWarningKind::Metadata,
            message: m,
        })
    };
    let description = meta
        .description
        .as_deref()
        .map(plain)
        .filter(|d| !d.is_empty())
        .or_else(|| abstract_text.map(str::to_string));
    let language = match meta.language.as_deref().map(str::trim) {
        Some(l) if language_tag(l) => l.to_string(),
        Some(l) => {
            warn(format!(
                "\\maleficiumlanguage{{{l}}} is not a language tag such as en or pt-BR: the page says en"
            ));
            "en".to_string()
        }
        None => "en".to_string(),
    };
    let canonical = match meta.canonical.as_deref().map(tex_url) {
        Some(c) if canonical_url(&c) => Some(c),
        Some(c) => {
            warn(format!(
                "\\maleficiumcanonical{{{c}}} is not an absolute http or https url: the page has no canonical link"
            ));
            None
        }
        None => None,
    };
    reader::Head {
        language,
        description,
        canonical,
    }
}

/// The directories of the main file's `\graphicspath{{a/}{b/}}`, in order.
fn graphics_paths(tex: &str) -> Vec<String> {
    let tex = strip_comments(tex);
    let Some(arg) = command_arg(&tex, "graphicspath") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(off) = arg[i..].find('{') {
        match brace_group(&arg, i + off) {
            Some((dir, end)) => {
                out.push(dir.trim().to_string());
                i = end;
            }
            None => break,
        }
    }
    out
}

/// A project file named relative to the main file's folder: resolved
/// inside the root (symlinks that escape are refused) and a regular file.
/// Returns it and its root-relative path.
fn local_file(
    cx: &Core,
    root_id: &str,
    root: &Path,
    main_dir_rel: &Utf8UnixPath,
    widget: &str,
    rel: &str,
) -> Result<(PathBuf, Utf8UnixPathBuf), String> {
    let joined = main_dir_rel.join(rel);
    let canon = crate::fs::resolve_in(cx, root_id, joined.as_str())
        .map_err(|e| format!("widget {widget}: {rel}: {e}"))?;
    if !canon.is_file() {
        return Err(format!("widget {widget}: {rel} is not a file"));
    }
    let source =
        crate::fs::rel_to(root, &canon).map_err(|e| format!("widget {widget}: {rel}: {e}"))?;
    Ok((canon, source))
}

/// Why a built-in's `remote=` url cannot be exported: it must be https.
fn remote_url_refusal(widget: &str, role: &str, url: &str) -> Option<String> {
    (!url.starts_with("https://") || url.len() < 9)
        .then(|| format!("widget {widget}: remote asset {role} must be an https url, not `{url}`"))
}

/// Why a declared `sha256=` does not hold for the local copy of `role`.
fn sha_refusal(widget: &str, role: &str, declared: &str, sha: &str) -> Option<String> {
    (!declared.eq_ignore_ascii_case(sha)).then(|| {
        format!(
            "widget {widget}: sha256 {declared} does not match the {role} file (computed {sha})"
        )
    })
}

/// [`hash_file`]'s sha256, kept per file while its size and modification
/// time stay the same, so diagnostics do not hash a large video each time.
fn cached_sha(path: &Path) -> Result<String, String> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    type Seen = HashMap<PathBuf, (u64, Option<std::time::SystemTime>, String)>;
    static CACHE: OnceLock<Mutex<Seen>> = OnceLock::new();
    let meta =
        std::fs::metadata(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let stamp = (meta.len(), meta.modified().ok());
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some((len, at, sha)) = cache.lock().ok().and_then(|c| c.get(path).cloned())
        && (len, at) == stamp
        && at.is_some()
    {
        return Ok(sha);
    }
    let (sha, _) = hash_file(path)?;
    if let Ok(mut c) = cache.lock() {
        c.insert(path.to_path_buf(), (stamp.0, stamp.1, sha.clone()));
    }
    Ok(sha)
}

/// What the export would refuse about runtime widget `w` of `main_rel`'s
/// last compile (whose widgets are `list`), in the export's own words: its
/// record bound to its runtime (a built-in, or a custom one that is there
/// and valid; a missing or invalid one exports as its poster, so it binds
/// nothing here), every bound file a regular file inside the project,
/// within its role's cap for a custom runtime, and a built-in's `remote=`
/// an https url whose declared `sha256=` its local copy matches. Widgets
/// without a runtime pass.
pub fn check_widget(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    list: &[Widget],
    w: &Widget,
) -> Result<(), String> {
    let Some(r) = w.runtime.as_deref() else {
        return Ok(());
    };
    let (m, custom) = match w.kind {
        WidgetType::Custom => match crate::widget_approval::runtime_users(list)
            .get(r)
            .and_then(|u| crate::widget_approval::snapshot_runtime(cx, root_id, r, &u.origins).ok())
            .and_then(|s| s.manifest)
        {
            Some(m) => (m, true),
            None => return Ok(()),
        },
        _ => match w.kind.builtin() {
            Some(b) => (b.manifest.clone(), false),
            None => return Ok(()),
        },
    };
    let bound = crate::runtimes::bind(w, &m)?;
    let root = crate::fs::session_root(cx, root_id)?;
    let main_dir_rel = crate::fs::main_dir(main_rel);
    let remote = option(w, "remote").filter(|u| !custom && !u.is_empty());
    let remote_role = m
        .sources
        .iter()
        .find(|(_, s)| s.remote)
        .map(|(role, _)| role.as_str());
    if let (Some(url), Some(role)) = (remote, remote_role)
        && let Some(why) = remote_url_refusal(&w.id, role, url)
    {
        return Err(why);
    }
    let declared = option(w, "sha256").filter(|s| !s.is_empty());
    for (key, s) in &bound.sources {
        let (canon, _) = local_file(cx, root_id, &root, main_dir_rel, &w.id, s.path.as_str())?;
        if custom {
            let bytes = std::fs::metadata(&canon)
                .map_err(|e| format!("cannot read {}: {e}", canon.display()))?
                .len();
            crate::runtimes::check_size(w, &m, key, bytes)?;
        }
        if let (Some(_), Some(role), Some(d)) = (remote, remote_role, declared)
            && role == s.role
            && let Some(why) = sha_refusal(&w.id, role, d, &cached_sha(&canon)?)
        {
            return Err(why);
        }
    }
    Ok(())
}

/// [`check_widget`] over every widget of `main_rel`'s compiled `paper`:
/// each refusal with its widget's id, in reading order.
pub fn check_compiled(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    paper: &crate::widgets::Paper,
) -> Vec<(String, String)> {
    let list = paper.list();
    list.widgets
        .iter()
        .filter_map(|w| {
            check_widget(cx, root_id, main_rel, &list.widgets, w)
                .err()
                .map(|e| (w.id.clone(), e))
        })
        .collect()
}

// ---- the planner --------------------------------------------------------

struct Plan<'a> {
    cx: &'a Core,
    root_id: &'a str,
    main_rel: &'a Utf8UnixPath,
    root: PathBuf,
    main_dir_rel: &'a Utf8UnixPath,
    profile: BundleProfile,
    /// The paper's theme: posters are keyed by it.
    theme: &'a crate::theme::Theme,
    assets: BTreeMap<String, Asset>,
    warnings: Vec<BundleWarning>,
    /// Whether custom runtimes are judged (export) or not (preview).
    gate: Gate,
    /// The widgets using each custom runtime.
    users: BTreeMap<String, crate::widget_approval::Users>,
    /// Each custom runtime read and judged once per export.
    runtimes: BTreeMap<String, std::rc::Rc<RuntimeUse>>,
    /// The manifest's `runtimes` map: every runtime a live widget runs.
    runtime_entries: Map<String, Value>,
    /// Custom widgets that fall back to their posters, by runtime: why, and
    /// which widgets.
    fallbacks: BTreeMap<String, (Fallback, Vec<String>)>,
    /// The kit a widget's runtime may list.
    kit: &'a crate::kit::KitSet,
    /// The kit modules a live widget runs, spliced in at mount: each is
    /// stored once, whatever the number of widgets listing it.
    kit_used: BTreeSet<String>,
    /// Each live runtime widget's manifest, by widget id: who owns each
    /// document param is settled from them once every widget is planned.
    live: BTreeMap<String, crate::runtimes::RuntimeManifest>,
    /// Whether a live custom widget declares `capabilities.wasm`: a
    /// single-file bundle srcdocs its widgets, so the reader page inherits
    /// down and must carry the token too (its own frame-src union's
    /// companion).
    wasm_live: bool,
    /// The video players live runtimes declare (`capabilities.players`):
    /// the reader frames them on a widget's `player-open`, so the page's
    /// `frame-src` names them. The in-app article leaves them out.
    players: BTreeSet<crate::runtimes::Player>,
    /// The note a fallback widget's figure carries, by widget id.
    notes: BTreeMap<String, String>,
    /// Widgets the in-app article holds back for approval, by widget id:
    /// their runtime is not approved.
    gated: BTreeSet<String>,
}

/// Whether an export judges custom runtimes against the approval store
/// (running all but the revoked), runs them unjudged (the browser
/// preview), or renders the in-app article (only approved runtimes run; the
/// others are held back for approval).
#[derive(Clone, Copy)]
enum Gate {
    Approvals,
    Preview,
    Article,
}

/// Why a custom widget exports as its poster.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Fallback {
    Missing,
    Invalid(String),
    Unapproved,
    Revoked,
}

impl Fallback {
    /// The manifest's `fallback` value.
    fn name(&self) -> &'static str {
        match self {
            Fallback::Missing => "runtime-missing",
            Fallback::Invalid(_) => "runtime-invalid",
            Fallback::Unapproved => "unapproved",
            Fallback::Revoked => "revoked",
        }
    }

    /// The note under the poster.
    fn note(&self, r: &str) -> String {
        let why = match self {
            Fallback::Missing => "is not installed",
            Fallback::Invalid(_) => "did not pass validation",
            Fallback::Unapproved | Fallback::Revoked => "was not approved by the author",
        };
        format!("Interactive version not included in this copy: runtime {r} {why}.")
    }

    /// The export warning for the runtime and the widgets it affects.
    fn warning(&self, r: &str, ids: &str) -> String {
        match self {
            Fallback::Missing => format!(
                "runtime {r} is not installed in this project (no {}/{r}/{}): {ids} export as posters only.",
                crate::runtimes::RUNTIMES_DIR,
                crate::runtimes::MANIFEST
            ),
            Fallback::Invalid(reason) => {
                format!("runtime {r} is invalid ({reason}): {ids} export as posters only.")
            }
            Fallback::Unapproved => format!(
                "runtime {r} is not approved in this project: {ids} export as posters only. Approve it in {} and export again.",
                crate::widget_approval::PANEL
            ),
            Fallback::Revoked => format!(
                "runtime {r} is revoked in this project: {ids} export as posters only. Approve it in {} to export it live.",
                crate::widget_approval::PANEL
            ),
        }
    }
}

/// A custom runtime as this export found it.
enum RuntimeUse {
    Unusable(Fallback),
    Valid(Box<ValidRuntime>),
}

/// A valid package: the snapshot that was hashed (and judged), its
/// manifest, and why its widgets do not run live, if they do not.
struct ValidRuntime {
    snap: crate::widget_approval::RuntimeSnapshot,
    manifest: crate::runtimes::RuntimeManifest,
    verdict: Option<Fallback>,
}

/// A runtime widget's folded document, bound options and kit modules, the
/// first two absent when it falls back to its poster.
type CustomPlan = (Option<String>, Option<Map<String, Value>>, Vec<String>);

impl Plan<'_> {
    fn warn(&mut self, kind: BundleWarningKind, message: String) {
        self.warnings.push(BundleWarning { kind, message });
    }

    /// Runtime `r` read once for this export, judged unless previewing.
    fn runtime(&mut self, r: &str) -> Result<std::rc::Rc<RuntimeUse>, String> {
        if let Some(u) = self.runtimes.get(r) {
            return Ok(u.clone());
        }
        let users = self.users.get(r).cloned().unwrap_or_default();
        let checked = match self.gate {
            Gate::Approvals | Gate::Article => crate::widget_approval::Reader(self.cx)
                .check(self.root_id, r, &users)
                .map(|c| (c.snapshot, c.status)),
            Gate::Preview => {
                crate::widget_approval::snapshot_runtime(self.cx, self.root_id, r, &users.origins)
                    .map(|s| (s, None))
            }
        };
        let used = match checked {
            Err(_) => RuntimeUse::Unusable(Fallback::Missing),
            Ok((snap, status)) => match snap.manifest.clone() {
                None => {
                    let reason = snap.invalid.clone().unwrap_or_default();
                    let reason = reason
                        .strip_prefix(&format!("runtime {r}: "))
                        .map(str::to_string)
                        .unwrap_or(reason);
                    RuntimeUse::Unusable(Fallback::Invalid(reason))
                }
                Some(manifest) => {
                    use crate::widget_approval::WidgetApprovalStatus as S;
                    if let Err(why) = self.kit_of(&manifest) {
                        let used = std::rc::Rc::new(RuntimeUse::Unusable(Fallback::Invalid(why)));
                        self.runtimes.insert(r.to_string(), used.clone());
                        return Ok(used);
                    }
                    let verdict = match (self.gate, status) {
                        (Gate::Preview, _) => None,
                        (_, Some(S::Approved(_))) => None,
                        (_, Some(S::ApprovalRequired(a)))
                            if a.cause == maleficium_events::WidgetApprovalCause::Revoked =>
                        {
                            Some(Fallback::Revoked)
                        }
                        // Approval gates running a runtime inside the app, not
                        // what an export ships: the reader's sandbox holds a
                        // live widget either way. A revoked runtime stays a
                        // poster, the author's own no.
                        (Gate::Approvals, _) => None,
                        (_, _) => Some(Fallback::Unapproved),
                    };
                    RuntimeUse::Valid(Box::new(ValidRuntime {
                        snap,
                        manifest,
                        verdict,
                    }))
                }
            },
        };
        let used = std::rc::Rc::new(used);
        self.runtimes.insert(r.to_string(), used.clone());
        Ok(used)
    }

    /// The kit modules a runtime's widgets get, in splice order, as names.
    fn kit_of(&self, m: &crate::runtimes::RuntimeManifest) -> Result<Vec<String>, String> {
        let Some(kit) = &m.kit else {
            return Ok(Vec::new());
        };
        Ok(self
            .kit
            .resolve(&kit.modules)?
            .iter()
            .map(|m| m.name.clone())
            .collect())
    }

    fn fall_back(&mut self, r: &str, id: &str, why: Fallback) {
        self.notes.insert(id.to_string(), why.note(r));
        self.fallbacks
            .entry(r.to_string())
            .or_insert_with(|| (why, Vec::new()))
            .1
            .push(id.to_string());
    }

    fn local(&self, widget: &str, rel: &str) -> Result<(PathBuf, Utf8UnixPathBuf), String> {
        local_file(
            self.cx,
            self.root_id,
            &self.root,
            self.main_dir_rel,
            widget,
            rel,
        )
    }

    fn mode_for(&self, inline_opt: bool) -> Mode {
        if self.profile == BundleProfile::SingleFile || inline_opt {
            Mode::Inline
        } else {
            Mode::Bundled
        }
    }

    fn insert(&mut self, key: String, a: Asset) -> Result<(), String> {
        if self.assets.insert(key.clone(), a).is_some() {
            return Err(format!("two assets would be keyed `{key}`"));
        }
        Ok(())
    }

    fn add_local(
        &mut self,
        key: String,
        widget: &str,
        rel: &str,
        inline_opt: bool,
    ) -> Result<(), String> {
        let (canon, source) = self.local(widget, rel)?;
        let (sha, bytes) = hash_file(&canon)?;
        let ext = safe_ext(rel);
        let a = Asset {
            mode: self.mode_for(inline_opt),
            mime: fold::mime_for(&ext).to_string(),
            sha,
            bytes,
            ext,
            source: Some(source),
            url: None,
            data: Bytes::File(canon),
        };
        self.insert(key, a)
    }

    fn add_mem(
        &mut self,
        key: String,
        ext: &str,
        data: Vec<u8>,
        inline_opt: bool,
    ) -> Result<(), String> {
        let a = Asset {
            mode: self.mode_for(inline_opt),
            mime: fold::mime_for(ext).to_string(),
            sha: sha_of(&data),
            bytes: data.len() as u64,
            ext: ext.to_string(),
            source: None,
            url: None,
            data: Bytes::Mem(data),
        };
        self.insert(key, a)
    }

    /// A remote asset, hashed from its local copy. With no local copy the
    /// hash needs a download, and Maleficium does not fetch: refused.
    fn add_remote(
        &mut self,
        key: String,
        widget: &str,
        role: &str,
        url: &str,
        local: Option<&str>,
        declared_sha: Option<&str>,
    ) -> Result<(), String> {
        if let Some(why) = remote_url_refusal(widget, role, url) {
            return Err(why);
        }
        let ext = safe_ext(url.split(['?', '#']).next().unwrap_or(url));
        let Some(rel) = local else {
            return Err(format!(
                "widget {widget}: remote asset {role} ({url}) has no local copy, so hashing it needs a download, and Maleficium does not fetch. Put a local copy of the file next to the paper."
            ));
        };
        let (canon, source) = self.local(widget, rel)?;
        let (sha, bytes) = hash_file(&canon)?;
        if let Some(why) = declared_sha.and_then(|d| sha_refusal(widget, role, d, &sha)) {
            return Err(why);
        }
        let a = Asset {
            mode: Mode::Remote,
            mime: fold::mime_for(&ext).to_string(),
            sha,
            bytes,
            ext,
            source: Some(source),
            url: Some(url.to_string()),
            data: Bytes::None,
        };
        self.insert(key, a)
    }
}

fn json_number_or_string(v: &str) -> Value {
    if !v.is_empty() && v.len() < 15 && v.bytes().all(|c| c.is_ascii_digit()) {
        v.parse::<u64>().map_or_else(|_| v.into(), Value::from)
    } else {
        v.into()
    }
}

/// The options a runtime receives: everything but the export-only keys,
/// digits as numbers.
pub(crate) fn runtime_options(w: &Widget) -> Map<String, Value> {
    w.options
        .iter()
        .filter(|o| !matches!(o.key.as_str(), "remote" | "sha256" | "inline"))
        .map(|o| (o.key.clone(), json_number_or_string(&o.value)))
        .collect()
}

/// The licence notice a folded runtime document ends with: the runtime and
/// each vendored library, name, version, licence and licence text, in one
/// HTML comment that no text can close (every `--` is split).
fn licence_block(
    m: &crate::runtimes::RuntimeManifest,
    files: &BTreeMap<String, Vec<u8>>,
) -> String {
    let text = |p: &str| {
        files
            .get(p)
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .unwrap_or_default()
    };
    let mut body = format!(
        "\n{} {} ({})\n{}",
        m.name,
        m.version,
        m.license,
        text("LICENSE")
    );
    for v in &m.vendored {
        body.push_str(&format!(
            "\n{} {} ({})\n{}",
            v.name,
            v.version,
            v.license,
            text(&v.license_file)
        ));
    }
    let mut safe = String::with_capacity(body.len());
    for c in body.chars() {
        if c == '-' && safe.ends_with('-') {
            safe.push(' ');
        }
        safe.push(c);
    }
    format!("<!-- Licences:{safe} -->")
}

/// A custom widget with no usable poster whose map still names one: its
/// poster was rendered for an older state (often a changed runtime
/// digest). The export keeps the placeholder and says so; it never refuses.
fn stale_custom_poster(p: &Plan, w: &Widget) -> Option<String> {
    use crate::widgets::poster::cache::{custom_key_now, map_key_for};
    if matches!(p.gate, Gate::Preview) {
        return None;
    }
    let r = w.runtime.as_deref().unwrap_or("");
    let mapped = map_key_for(p.cx, p.root_id, p.main_rel, &w.id)?;
    let (now, _) = custom_key_now(p.cx, p.root_id, p.main_rel, w, p.theme, &p.users)?;
    (mapped != now).then(|| {
        format!(
            "widget {}: its poster was rendered for an older state of runtime {r}; it shows a placeholder until the next compile renders it.",
            w.id
        )
    })
}

/// Warns of what folding `who`'s document left out: files not inlined,
/// references its policy blocks (`hint` says how to allow one) and fold
/// limits. `sep` follows `who` before the first two.
fn warn_folded(p: &mut Plan, who: &str, sep: &str, folded: &fold::Folded, hint: &str) {
    if !folded.unfolded.is_empty() {
        let shown: Vec<_> = folded.unfolded.iter().take(8).cloned().collect();
        let more = folded.unfolded.len() - shown.len();
        p.warn(
            BundleWarningKind::UnfoldedFiles,
            format!(
                "{who}{sep}files not inlined, so a page that fetches them at run time will not find them: {}{}",
                shown.join(", "),
                if more > 0 { format!(" and {more} more") } else { String::new() }
            ),
        );
    }
    for e in &folded.external {
        p.warn(
            BundleWarningKind::ExternalReference,
            format!("{who}{sep}references {e}, which its policy blocks{hint}"),
        );
    }
    for n in &folded.notes {
        p.warn(BundleWarningKind::FoldLimit, format!("{who}: {n}"));
    }
}

/// A custom runtime's widget document: its judged snapshot folded with its
/// own policy (the origins it declares, and 'wasm-unsafe-eval' only when
/// it declared capabilities.wasm) and its licences, when it has one. The
/// snapshot's files are folded, never a second read of the folder.
fn custom_document(
    p: &mut Plan,
    id: &str,
    r: &str,
    snap: &crate::widget_approval::RuntimeSnapshot,
    m: &crate::runtimes::RuntimeManifest,
) -> Result<String, String> {
    let fold_input: BTreeMap<String, Vec<u8>> = snap
        .files
        .iter()
        .filter(|(path, _)| !m.is_metadata(path))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let folded = fold::fold_bundle(
        &fold_input,
        &fold::widget_policy_for(Some(&m.origins), m.capabilities.wasm),
    )
    .map_err(|e| format!("widget {id}: runtime {r}: {e}"))?;
    warn_folded(
        p,
        &format!("widget {id}: runtime {r}"),
        " ",
        &folded,
        " unless the runtime declares the origin",
    );
    if m.license.is_empty() {
        return Ok(folded.html);
    }
    Ok(folded.html + &licence_block(m, &snap.files))
}

/// A widget a runtime runs, built-in or custom, on one path: the runtime
/// resolved (a built-in from this build; a custom one read and judged once
/// per export), the widget bound to its `runtime.json` (an error refuses
/// the export), its sources added, its document folded and its runtime
/// listed. A custom widget whose runtime cannot run is left to its poster
/// with a note. Returns the document and the bound options when live.
fn plan_runtime(
    p: &mut Plan,
    w: &Widget,
    sources: &mut Map<String, Value>,
    inline_opt: bool,
) -> Result<CustomPlan, String> {
    let id = w.id.clone();
    let r = w.runtime.clone().unwrap_or_default();
    let builtin = match w.kind.builtin() {
        Some(kind) => Some(
            crate::builtins::by_ref(&r)
                .filter(|b| b.manifest.name == kind.manifest.name)
                .ok_or_else(|| format!("widget {id}: no {r} runtime in this build"))?,
        ),
        None => None,
    };
    let used = match builtin {
        Some(_) => None,
        None => Some(p.runtime(&r)?),
    };
    let (m, custom) = match (builtin, used.as_deref()) {
        (Some(b), _) => (&b.manifest, None),
        (None, Some(RuntimeUse::Valid(v))) => (&v.manifest, Some(&**v)),
        (None, Some(RuntimeUse::Unusable(why))) => {
            p.fall_back(&r, &id, why.clone());
            return Ok((None, None, Vec::new()));
        }
        (None, None) => unreachable!("a custom runtime is always read"),
    };
    let bound = crate::runtimes::bind(w, m)?;
    if let Some(why) = custom.and_then(|v| v.verdict.as_ref()) {
        p.fall_back(&r, &id, why.clone());
        // The in-app article offers approval in place of the note.
        if matches!(p.gate, Gate::Article) && *why == Fallback::Unapproved {
            p.notes.insert(
                id.clone(),
                "This interactive figure needs your approval before it runs here.".to_string(),
            );
            p.gated.insert(id.clone());
        }
        return Ok((None, None, Vec::new()));
    }
    p.live.insert(id.clone(), m.clone());
    let kit = p.kit_of(m).map_err(|e| format!("widget {id}: {e}"))?;
    p.kit_used.extend(kit.iter().cloned());
    // A live declaring widget runs srcdoc'd under the single-file reader
    // page: the page's own policy must carry the token, or the inherited
    // one blocks the compile. Folder widgets are documents of their own.
    if m.capabilities.wasm {
        p.wasm_live = true;
    }
    if !matches!(p.gate, Gate::Article) {
        p.players.extend(m.capabilities.players.iter().copied());
    }
    // A remote role (a built-in's) may come as remote= with its sha256=;
    // its local file, if given, is then the copy that is hashed.
    let remote = option(w, "remote").filter(|u| builtin.is_some() && !u.is_empty());
    let remote_role = m
        .sources
        .iter()
        .find(|(_, s)| s.remote)
        .map(|(role, _)| role.as_str());
    let mut remote_local: Option<&str> = None;
    for (key, s) in &bound.sources {
        if remote.is_some() && remote_role == Some(s.role.as_str()) {
            remote_local = Some(s.path.as_str());
            continue;
        }
        let asset = format!("{id}-{key}");
        p.add_local(asset.clone(), &id, s.path.as_str(), inline_opt)?;
        // A package's caps hold its sources; a built-in is trusted.
        if builtin.is_none() {
            let bytes = p.assets.get(&asset).map_or(0, |a| a.bytes);
            crate::runtimes::check_size(w, m, key, bytes)?;
        }
        sources.insert(key.clone(), asset.into());
    }
    if let (Some(url), Some(role)) = (remote, remote_role) {
        let asset = format!("{id}-{role}");
        p.add_remote(
            asset.clone(),
            &id,
            role,
            url,
            remote_local,
            option(w, "sha256").filter(|s| !s.is_empty()),
        )?;
        sources.insert(role.into(), asset.into());
    }
    let (doc, digest) = match (builtin, custom) {
        (Some(b), _) => (
            fold::widget_document(&b.host, &fold::widget_policy(None)),
            sha_of(b.host.as_bytes()),
        ),
        (None, Some(v)) => (
            custom_document(p, &id, &r, &v.snap, m)?,
            v.snap.digest.clone(),
        ),
        (None, None) => unreachable!("a live widget has a runtime"),
    };
    let mut entry = json!({
        "name": m.name,
        "version": m.version,
        "builtin": builtin.is_some(),
        "digest": digest,
        "capabilities": capabilities_json(&m.capabilities),
        "vendored": m.vendored.iter().map(|v| json!({
            "name": v.name, "version": v.version, "license": v.license
        })).collect::<Vec<_>>(),
    });
    // An html folder declares no licence.
    if !m.license.is_empty() {
        entry["license"] = m.license.clone().into();
    }
    p.runtime_entries.insert(r.clone(), entry);
    Ok((Some(doc), Some(bound.options), kit))
}

/// A runtime's capabilities as the manifest records them: `players` only
/// when it declares some.
fn capabilities_json(c: &crate::runtimes::Capabilities) -> Value {
    let mut j = json!({ "webgl": c.webgl, "wasm": c.wasm });
    if !c.players.is_empty() {
        j["players"] = json!(c.players.iter().map(|p| p.name()).collect::<Vec<_>>());
    }
    j
}

/// A built-in whose poster is its typeset area: `poster=` is ignored, as
/// the package warns.
fn crops_its_poster(w: &Widget) -> bool {
    w.kind
        .builtin()
        .is_some_and(|b| b.manifest.poster == crate::runtimes::PosterStrategy::Crop)
}

fn plan_widget(
    p: &mut Plan,
    w: &Widget,
    pdf: &hayro::hayro_syntax::Pdf,
    pdf_pages: u32,
) -> Result<Planned, String> {
    let id = w.id.clone();
    if w.page < 1 || w.page > pdf_pages {
        return Err(format!(
            "widget {id}: page {} is outside the pdf's {pdf_pages} pages",
            w.page
        ));
    }
    let mb = pdf.pages()[w.page as usize - 1].media_box();
    let slack = 1.0;
    if w.rect.x0 >= w.rect.x1
        || w.rect.y0 >= w.rect.y1
        || w.rect.x0 < mb.x0 - slack
        || w.rect.y0 < mb.y0 - slack
        || w.rect.x1 > mb.x1 + slack
        || w.rect.y1 > mb.y1 + slack
    {
        return Err(format!(
            "widget {id}: its rect lies outside the media box of page {}",
            w.page
        ));
    }
    let inline_opt = option(w, "inline").is_some_and(truthy);

    // The poster is what the pdf shows: the document's own, else the
    // cached auto-poster, else (a table's typeset rows, a placeholder)
    // cropped from the pdf.
    let poster_key = format!("{id}-poster");
    let cached = crate::widgets::poster::cache::cached_poster(
        p.cx, p.root_id, p.main_rel, w, p.theme, &p.users,
    );
    let source = crate::widgets::poster::poster_source(w, cached.as_deref());
    match source {
        PosterSource::Explicit(rel) if !crops_its_poster(w) => {
            p.add_local(poster_key.clone(), &id, &rel, inline_opt)?
        }
        PosterSource::Cached(png) => {
            let name = png.file_name().map(|n| n.to_string_lossy().into_owned());
            let rel = Path::new(crate::widgets::poster::cache::CACHE_DIR)
                .join(crate::widgets::poster::cache::POSTERS_DIR)
                .join(name.unwrap_or_default());
            p.add_local(poster_key.clone(), &id, &rel.to_string_lossy(), inline_opt)?
        }
        _ => {
            if w.kind == WidgetType::Custom
                && let Some(msg) = stale_custom_poster(p, w)
            {
                p.warn(BundleWarningKind::RuntimeDigestChanged, msg);
            }
            let png = crate::raster::crop_png(pdf, w.page, &w.rect)
                .map_err(|e| format!("widget {id}: {e}"))?;
            p.add_mem(poster_key.clone(), "png", png, inline_opt)?;
        }
    }

    let mut sources = Map::new();
    let (doc, bound_options, widget_kit) = plan_runtime(p, w, &mut sources, inline_opt)?;
    // A live widget's declared origins are its runtime's, from the snapshot
    // whose files are folded: the policy and the code match.
    let csp = p
        .live
        .get(&id)
        .map(|m| m.origins.clone())
        .filter(|o| !o.is_empty());
    let entry = (p.profile != BundleProfile::SingleFile && doc.is_some())
        .then(|| format!("widgets/{id}/index.html"));

    let mut j = Map::new();
    j.insert("id".into(), id.clone().into());
    j.insert(
        "type".into(),
        serde_json::to_value(w.kind).map_err(|e| e.to_string())?,
    );
    j.insert("runtime".into(), w.runtime.clone().into());
    if let Some(e) = entry {
        j.insert("entry".into(), e.into());
    }
    if !widget_kit.is_empty() {
        j.insert("kit".into(), json!(widget_kit));
    }
    j.insert("page".into(), w.page.into());
    j.insert(
        "rect".into(),
        json!([w.rect.x0, w.rect.y0, w.rect.x1, w.rect.y1]),
    );
    if let Some(l) = &w.label {
        j.insert("label".into(), l.clone().into());
    }
    if let Some(f) = &w.figure {
        j.insert("figure".into(), f.clone().into());
    }
    j.insert("poster".into(), poster_key.into());
    j.insert("alt".into(), w.alt.clone().into());
    j.insert("sources".into(), Value::Object(sources));
    match bound_options {
        Some(o) => {
            j.insert("options".into(), Value::Object(o));
        }
        None => {
            let r = w.runtime.as_deref().unwrap_or("");
            let why = p.fallbacks.get(r).map_or("", |(f, _)| f.name());
            j.insert("fallback".into(), why.into());
        }
    }
    if let Some(c) = &csp {
        j.insert(
            "csp".into(),
            serde_json::to_value(c).map_err(|e| e.to_string())?,
        );
    }
    Ok(Planned {
        json: Value::Object(j),
        id,
        doc,
        frames: csp.map(|c| c.frame_domains).unwrap_or_default(),
    })
}

// ---- the theme ------------------------------------------------------------

/// Where a folder bundle keeps kit module `name`.
fn kit_path(name: &str) -> String {
    format!("kit/{name}.js")
}

fn theme_json(id: &str) -> String {
    let v = json!({
        "id": id,
        "name": "Maleficium house",
        "contractVersion": CONTRACT_VERSION,
        "author": "Maleficium contributors",
        "license": "Apache-2.0",
        "modes": ["light", "dark"],
        "css": ["theme.css"],
        "fonts": []
    });
    serde_json::to_string_pretty(&v).unwrap_or_default() + "\n"
}

// ---- manifest -----------------------------------------------------------

fn validator() -> Result<jsonschema::Validator, String> {
    let schema: Value = serde_json::from_str(MANIFEST_SCHEMA)
        .map_err(|e| format!("the committed manifest schema is not json: {e}"))?;
    jsonschema::validator_for(&schema).map_err(|e| format!("the manifest schema is invalid: {e}"))
}

/// Checks a manifest against the committed schema and the invariants the
/// schema cannot express. Every violation is named.
pub fn validate_manifest(m: &Value) -> Result<(), String> {
    // paper.reader: closed shapes with named errors (the schema repeats
    // them). Absent means a bundle from before flags existed: still valid.
    let reader = &m["paper"]["reader"];
    if !reader.is_null() {
        let obj = reader
            .as_object()
            .ok_or_else(|| "paper.reader is not an object".to_string())?;
        if !obj
            .get("contents")
            .and_then(Value::as_str)
            .is_some_and(|s| matches!(s, "left" | "margin" | "top" | "inline" | "off"))
        {
            return Err(
                "paper.reader.contents is not left, margin, top, inline or off".to_string(),
            );
        }
        if !obj
            .get("measure")
            .and_then(Value::as_str)
            .is_some_and(|s| matches!(s, "narrow" | "default" | "wide" | "full"))
        {
            return Err("paper.reader.measure is not narrow, default, wide or full".to_string());
        }
    }
    let v = validator()?;
    let errors: Vec<String> = v
        .iter_errors(m)
        .map(|e| format!("{} at {}", e, e.instance_path()))
        .collect();
    if !errors.is_empty() {
        return Err(format!(
            "the manifest breaks its schema: {}",
            errors.join("; ")
        ));
    }
    let widgets = m["widgets"].as_array().cloned().unwrap_or_default();
    let assets = m["assets"].as_object().cloned().unwrap_or_default();
    let pages = m["pdf"]["pages"].as_u64().unwrap_or(0);
    let profile = m.get("profile").and_then(Value::as_str).unwrap_or("folder");
    let mut ids = BTreeSet::new();
    let mut last: Option<(u64, f64)> = None;
    for w in &widgets {
        let id = w["id"].as_str().unwrap_or("");
        if !ids.insert(id.to_string()) {
            return Err(format!("widget id `{id}` appears twice"));
        }
        let refs = std::iter::once(w["poster"].as_str()).chain(
            w.get("sources")
                .and_then(Value::as_object)
                .into_iter()
                .flat_map(|s| s.values().map(Value::as_str)),
        );
        for r in refs {
            let r = r.unwrap_or("");
            if !assets.contains_key(r) {
                return Err(format!(
                    "widget {id} names asset `{r}`, which does not exist"
                ));
            }
        }
        let page = w["page"].as_u64().unwrap_or(0);
        if page > pages {
            return Err(format!("widget {id} is on page {page} of {pages}"));
        }
        let r: Vec<f64> = w["rect"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_f64).collect())
            .unwrap_or_default();
        if r.len() != 4 || r[0] >= r[2] || r[1] >= r[3] {
            return Err(format!("widget {id} has a rect that is not x0<x1, y0<y1"));
        }
        // Document order: page, then top to bottom.
        let top = r[3];
        if let Some((lp, lt)) = last
            && (page < lp || (page == lp && top > lt))
        {
            return Err(format!("widget {id} is out of document order"));
        }
        last = Some((page, top));
        if profile == "single-file" && w.get("entry").is_some() {
            return Err(format!("widget {id} has an entry in a single-file bundle"));
        }
    }
    validate_kit(m, &widgets, profile)?;
    // Runtimes: every live runtime widget's runtime is listed and every
    // listed runtime is run by a live widget; a listed runtime's name and
    // major match its ref (an html folder's name is its ref); a built-in is
    // flagged, known to this build and runs widgets of its own kind, a
    // custom runtime runs custom widgets under a name no built-in takes; a
    // fallback widget carries nothing to run.
    let runtimes = m["runtimes"].as_object().cloned().unwrap_or_default();
    let mut used = BTreeSet::new();
    for w in &widgets {
        let id = w["id"].as_str().unwrap_or("");
        let kind = w["type"].as_str().unwrap_or("");
        let r = w["runtime"].as_str().unwrap_or("");
        let custom = kind == "custom";
        if w.get("fallback").is_some() {
            let empty = w["sources"].as_object().is_some_and(|s| s.is_empty());
            if !empty || w.get("entry").is_some() || w.get("options").is_some() {
                return Err(format!(
                    "widget {id} falls back to its poster but carries sources, an entry or options"
                ));
            }
            continue;
        }
        let Some(e) = runtimes.get(r) else {
            return Err(format!(
                "widget {id} runs runtime {r}, which the manifest does not list"
            ));
        };
        let runs_its_kind = if custom {
            e["builtin"] == false
        } else {
            e["builtin"] == true && e["name"] == kind
        };
        if !runs_its_kind {
            return Err(format!(
                "widget {id} is a {kind} widget, which runtime {r} does not run"
            ));
        }
        used.insert(r.to_string());
    }
    for (r, e) in &runtimes {
        if !used.contains(r) {
            return Err(format!("runtime {r} is listed but no live widget runs it"));
        }
        let major = e["version"]
            .as_str()
            .and_then(|v| v.split('.').next())
            .unwrap_or("");
        let name = e["name"].as_str().unwrap_or("");
        let named = if crate::runtimes::html_folder(r).is_some() {
            name.to_string()
        } else {
            format!("{name}@{major}")
        };
        let known = if e["builtin"] == true {
            crate::builtins::by_ref(r).is_some()
        } else {
            crate::runtimes::valid_ref(r) || crate::runtimes::html_folder(r).is_some()
        };
        if !known || named != *r {
            return Err(format!(
                "runtime {r} is listed as {named}, or is not the built-in or package it is flagged as"
            ));
        }
    }
    if profile == "single-file" {
        if assets.values().any(|a| a["mode"] == "bundled") {
            return Err("a single-file bundle has a bundled asset".to_string());
        }
        if !m["pdf"]["path"].is_null() {
            return Err("a single-file bundle must inline its pdf".to_string());
        }
    } else if m["pdf"]["path"] != "paper.pdf" {
        return Err("a folder bundle keeps its pdf at paper.pdf".to_string());
    }
    Ok(())
}

/// The kit record: every module a widget lists is stored, every stored
/// module is listed by a widget, a widget's list runs each module after the
/// modules it reads, and a folder bundle names where each module sits.
fn validate_kit(m: &Value, widgets: &[Value], profile: &str) -> Result<(), String> {
    let modules = m["kit"]["modules"].as_object().cloned().unwrap_or_default();
    if m.get("kit").is_some()
        && m["kit"]["version"]
            != format!(
                "{}@{}",
                crate::runtimes::KIT_NAME,
                crate::runtimes::KIT_MAJOR
            )
    {
        return Err("the kit is not a version this build reads".to_string());
    }
    let mut used = BTreeSet::new();
    for w in widgets {
        let id = w["id"].as_str().unwrap_or("");
        let Some(list) = w.get("kit").and_then(Value::as_array) else {
            continue;
        };
        if w.get("fallback").is_some() {
            return Err(format!("widget {id} runs no runtime but lists kit modules"));
        }
        let mut seen = BTreeSet::new();
        for n in list.iter().map(|n| n.as_str().unwrap_or("")) {
            let Some(e) = modules.get(n) else {
                return Err(format!(
                    "widget {id} lists kit module `{n}`, which the manifest does not store"
                ));
            };
            for d in e["deps"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                if !seen.contains(d) {
                    return Err(format!(
                        "widget {id} runs kit module `{n}` before `{d}`, which it reads"
                    ));
                }
            }
            seen.insert(n);
            used.insert(n.to_string());
        }
    }
    for (n, e) in &modules {
        if !used.contains(n) {
            return Err(format!("kit module `{n}` is stored but no widget runs it"));
        }
        let has_path = e.get("path").is_some();
        if has_path == (profile == "single-file") || (has_path && e["path"] != kit_path(n)) {
            return Err(format!(
                "kit module `{n}` has the wrong place for a {profile} bundle"
            ));
        }
    }
    Ok(())
}

// ---- writing ------------------------------------------------------------

/// Serializes JSON for a `<script type="application/json">` island: `<` is
/// escaped so no string can close the element.
fn island(id: &str, v: &Value) -> String {
    let s = serde_json::to_string(v)
        .unwrap_or_default()
        .replace('<', "\\u003c");
    format!("<script type=\"application/json\" id=\"{id}\">{s}</script>")
}

/// Each widget's mount unit: caption fields from the widget list, and the
/// poster as a bundled path or an inline `data:` url.
fn mounts<'a>(
    list: &'a [Widget],
    assets: &BTreeMap<String, Asset>,
    notes: &BTreeMap<String, String>,
    gated: &BTreeSet<String>,
) -> Result<Vec<reflow::article::Mount<'a>>, String> {
    list.iter()
        .map(|w| {
            let key = format!("{}-poster", w.id);
            let a = assets
                .get(&key)
                .ok_or_else(|| format!("widget {}: it has no poster asset", w.id))?;
            let poster = match (a.mode, &a.data) {
                (Mode::Bundled, _) => a.path(),
                (_, Bytes::File(p)) => data_url(&a.mime, &read_verified(p, &a.sha)?),
                (_, Bytes::Mem(b)) => data_url(&a.mime, b),
                _ => return Err(format!("widget {}: its poster has no bytes", w.id)),
            };
            let kind = w.kind.name();
            let size_key =
                crate::widgets::params::option_with(w.kind, crate::runtimes::OptionFormat::Size);
            let size = size_key
                .and_then(|key| w.options.iter().find(|o| o.key == key))
                .map(|o| crate::widgets::params::size(&o.value))
                .transpose()
                .map_err(|e| format!("widget {}: {e}", w.id))?;
            let rect = (w.rect.x1 - w.rect.x0, w.rect.y1 - w.rect.y0);
            let (frame, fraction) = reflow::article::frame(
                size_key.is_some(),
                size,
                author_pt(&w.options, "width"),
                w.line_width,
                rect,
            );
            Ok(reflow::article::Mount {
                id: &w.id,
                kind,
                figure: w.figure.as_deref(),
                label: w.label.as_deref(),
                alt: &w.alt,
                width: frame.0,
                height: frame.1,
                fraction,
                poster,
                note: notes.get(&w.id).cloned(),
                approval_required: gated.contains(&w.id),
            })
        })
        .collect()
}

/// An author's `width=`/`height=` sidecar value in points: the package
/// canonicalizes dims through a length, so a well-formed one ends in `pt`.
/// Anything else is no dims, never a failure.
fn author_pt(options: &[crate::widgets::WidgetOption], key: &str) -> Option<f64> {
    options
        .iter()
        .find(|o| o.key == key)
        .and_then(|o| o.value.strip_suffix("pt"))
        .and_then(|n| n.parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v > 0.0)
}

/// An app-owned scratch folder for one conversion (`convert/`) and its
/// figures, removed when the run ends either way.
pub(crate) struct Scratch(pub(crate) PathBuf);

impl Scratch {
    /// A fresh `<parent>/<prefix>-<pid>-<n>` holding an empty `convert/`.
    pub(crate) fn new(parent: &Path, prefix: &str) -> Result<Scratch, String> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = parent.join(format!("{prefix}-{}-{n}", std::process::id()));
        if dir.exists() {
            std::fs::remove_dir_all(&dir)
                .map_err(|e| format!("cannot clear {}: {e}", dir.display()))?;
        }
        std::fs::create_dir_all(dir.join("convert"))
            .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        Ok(Scratch(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // necro-allow rust/swallowed-error: best-effort cleanup; a failure leaves this run's scratch folder where it was made
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// At most this many log errors are quoted in the report.
const QUOTED_ERRORS: usize = 5;

/// Packages that only work with shell escape: the converter never enables
/// it, so a conversion that names one reports it as such. Mirrors the
/// compile's list (`structure/src/checks.rs` `SHELL_ESCAPE_PACKAGES`).
const SHELL_ESCAPE_PACKAGES: &[&str] = &[
    "minted",
    "pythontex",
    "svg",
    "gnuplottex",
    "auto-pst-pdf",
    "bashful",
    "shellesc",
];

/// Whether a missing bundle file is one of those shell-escape packages.
fn shell_escape_package(file: &str) -> Option<&str> {
    let base = file.rsplit('/').next().unwrap_or(file);
    let stem = base
        .strip_suffix(".sty")
        .or_else(|| base.strip_suffix(".cls"))?;
    SHELL_ESCAPE_PACKAGES.iter().find(|p| **p == stem).copied()
}

/// The report lines for what the article pipeline found.
fn article_warnings(
    log: &str,
    log_errors: &[String],
    issues: &[reflow::article::Issue],
) -> Vec<BundleWarning> {
    use reflow::article::Issue;
    let mut out = Vec::new();
    // The generic quote skips undefined-macro detail lines: each macro gets
    // its own warning below.
    let quoted: Vec<&String> = log_errors
        .iter()
        .filter(|l| !l.starts_with("Error:undefined:"))
        .collect();
    if !quoted.is_empty() {
        let shown = quoted
            .iter()
            .take(QUOTED_ERRORS)
            .map(|l| l.as_str())
            .collect::<Vec<_>>()
            .join("; ");
        let more = quoted.len().saturating_sub(QUOTED_ERRORS);
        out.push(BundleWarning {
            kind: BundleWarningKind::Conversion,
            message: format!(
                "the conversion to HTML reported {} error{}; the article was still produced: {shown}{}",
                quoted.len(),
                if quoted.len() == 1 { "" } else { "s" },
                if more > 0 { format!(" and {more} more") } else { String::new() }
            ),
        });
    }
    // One warning per undefined macro: the article's spots first, then any
    // macro the log named that left no mark in the article.
    let mut groups: BTreeMap<String, usize> = BTreeMap::new();
    for i in issues {
        if let Issue::Undefined(found) = i {
            for u in found {
                groups.insert(u.name.clone(), u.spots);
            }
        }
    }
    for u in reflow::convert::undefined_from_log(log) {
        groups.entry(u.name).or_insert(u.spots);
    }
    let mut groups: Vec<(String, usize)> = groups.into_iter().collect();
    groups.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    for (name, spots) in groups {
        let where_ = if spots > 0 {
            format!(
                "{} spot{} in the article show{} raw TeX",
                spots,
                if spots == 1 { "" } else { "s" },
                if spots == 1 { "s" } else { "" }
            )
        } else {
            String::from("the converter reported it, but it left no mark in the article")
        };
        out.push(BundleWarning {
            kind: BundleWarningKind::Conversion,
            message: format!(
                "{name} is not defined ({where_}); the package is not in the TeX bundle: add it to your project folder next to your main file."
            ),
        });
    }
    // Files the log says the bundle lacks: shell-escape packages report as
    // such, the rest (too new for the pinned bundle, or never in TeX Live)
    // get the project-folder hint.
    let mut shell_reported: Vec<String> = Vec::new();
    for file in reflow::convert::missing_from_log(log) {
        if let Some(pkg) = shell_escape_package(&file) {
            if !shell_reported.contains(&pkg.to_string()) {
                shell_reported.push(pkg.to_string());
            }
        } else {
            out.push(BundleWarning {
                kind: BundleWarningKind::Conversion,
                message: super::compile::missing_package_text(&file),
            });
        }
    }
    for line in log.lines() {
        let lower = line.to_ascii_lowercase();
        if lower.contains("shell-escape")
            || lower.contains("shell escape")
            || lower.contains("write18")
        {
            // The compile's shape names the package (`Package minted
            // Error: ...`); otherwise any shell-escape package word on the
            // line does.
            let pkg = line
                .find("Package ")
                .and_then(|at| {
                    line[at + "Package ".len()..]
                        .split_whitespace()
                        .next()
                        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric() && c != '-'))
                })
                .filter(|w| !w.is_empty())
                .map(str::to_string)
                .or_else(|| {
                    line.split(|c: char| !c.is_alphanumeric() && c != '-' && c != '_')
                        .map(|w| w.trim_matches('-'))
                        .find(|w| SHELL_ESCAPE_PACKAGES.contains(w))
                        .map(str::to_string)
                });
            match pkg {
                Some(p) if !shell_reported.contains(&p) => shell_reported.push(p),
                None if !shell_reported.iter().any(|p| p.is_empty()) => {
                    shell_reported.push(String::new());
                }
                _ => {}
            }
        }
    }
    for pkg in shell_reported {
        out.push(BundleWarning {
            kind: BundleWarningKind::Conversion,
            message: if pkg.is_empty() {
                String::from(
                    "the conversion needs shell escape, which the converter never enables; the article was still produced.",
                )
            } else {
                format!(
                    "{pkg} needs shell escape, which the converter never enables; the article was still produced."
                )
            },
        });
    }
    for i in issues {
        out.push(match i {
            Issue::Undefined(_) => continue,
            Issue::Join(e) => BundleWarning {
                kind: BundleWarningKind::WidgetJoin,
                message: format!("the widgets could not be placed in the article ({e}); they are listed at its end"),
            },
            Issue::Equations(why) => BundleWarning {
                kind: BundleWarningKind::LiveEquation,
                message: format!("the live equations could not be filled in ({why}); their results show ?"),
            },
            Issue::Params(why) => BundleWarning {
                kind: BundleWarningKind::LiveEquation,
                message: format!("the document params could not be filled in ({why})"),
            },
            Issue::Figure(w) => BundleWarning {
                kind: BundleWarningKind::Figure,
                message: if w.file.is_empty() {
                    format!("a figure is not shown: {}", w.reason.describe())
                } else {
                    format!("figure {} is not shown: {}", w.file, w.reason.describe())
                },
            },
        });
    }
    out
}

fn data_url(mime: &str, bytes: &[u8]) -> String {
    format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

fn read_verified(path: &Path, sha: &str) -> Result<Vec<u8>, String> {
    let b = std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    if sha_of(&b) != sha {
        return Err(format!(
            "{} changed while it was being exported: run the export again",
            path.display()
        ));
    }
    Ok(b)
}

fn put(root: &Path, rel: &str, bytes: &[u8], total: &mut u64) -> Result<(), String> {
    let p = root.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    }
    std::fs::File::create(&p)
        .and_then(|mut f| f.write_all(bytes))
        .map_err(|e| format!("cannot write {}: {e}", p.display()))?;
    *total += bytes.len() as u64;
    Ok(())
}

/// Whether `dir` holds an earlier bundle of ours (its manifest names the
/// format): the only non-empty folder an export replaces.
fn is_earlier_bundle(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join("manifest.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .is_some_and(|v| v["format"] == FORMAT)
}

/// What an export may do at `dest` before anything is written.
fn check_destination(
    dirs: &crate::Dirs,
    root: &Path,
    dest: &str,
    profile: BundleProfile,
) -> Result<PathBuf, String> {
    let out = crate::export::destination(dirs, root, dest)?;
    if root.starts_with(&out) {
        return Err(
            "export destination contains the project: choose a folder outside it".to_string(),
        );
    }
    match std::fs::symlink_metadata(&out) {
        Err(_) => {}
        Ok(m) if m.file_type().is_symlink() => {
            return Err(format!(
                "export destination is a symlink: {}",
                out.display()
            ));
        }
        Ok(m) => match profile {
            BundleProfile::SingleFile => {
                if m.is_dir() {
                    return Err(format!(
                        "export destination is a folder: {}. The single-file profile writes one html file: pass a file path, such as {}",
                        out.display(),
                        out.join("paper.html").display()
                    ));
                }
            }
            _ => {
                if !m.is_dir() {
                    return Err(format!(
                        "export destination is a file: {}. The {} profile writes a folder: pass a path that does not exist yet (it is created) or an earlier bundle to replace",
                        out.display(),
                        profile_name(profile)
                    ));
                }
                let empty = std::fs::read_dir(&out)
                    .map_err(|e| format!("cannot list {}: {e}", out.display()))?
                    .next()
                    .is_none();
                if !empty && !is_earlier_bundle(&out) {
                    return Err(format!(
                        "export destination is not empty and is not an earlier bundle: {}. Pass a path that does not exist yet (it is created) or an earlier bundle to replace",
                        out.display()
                    ));
                }
            }
        },
    }
    Ok(out)
}

fn staging_name(out: &Path) -> PathBuf {
    let name = out
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    out.with_file_name(format!(".{name}.mfw-partial-{}", std::process::id()))
}

/// Removes whatever sits at `stage`, folder or file; nothing there is fine.
fn clear_stage(stage: &Path) -> Result<(), String> {
    let removed = match std::fs::symlink_metadata(stage) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => Err(e),
        Ok(m) if m.is_dir() => std::fs::remove_dir_all(stage),
        Ok(_) => std::fs::remove_file(stage),
    };
    removed.map_err(|e| format!("cannot clear {}: {e}", stage.display()))
}

/// Exports a paper bundle with default options; remote assets must have a
/// local copy.
pub fn export_bundle(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    dest: &str,
    profile: BundleProfile,
    size_cap_bytes: Option<u64>,
) -> Result<BundleExported, String> {
    export_bundle_with(
        cx,
        root_id,
        main_rel,
        dest,
        profile,
        &BundleOptions {
            size_cap_bytes,
            ..BundleOptions::default()
        },
    )
}

/// The browser preview: the single-file bundle of `main_rel`'s last compile.
/// The caller decides whether to open it. The preview runs custom runtimes
/// unjudged: the approval gate applies to exports and the in-app article
/// only.
pub fn preview_bundle(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    cancel: &CancelToken,
) -> Result<BundleExported, String> {
    let opts = BundleOptions {
        cancel: cancel.clone(),
        ..BundleOptions::default()
    };
    scratch_export(cx, root_id, main_rel, Gate::Preview, &opts).map(|(r, _)| r)
}

/// The in-app article: the single-file bundle of `main_rel`'s last compile,
/// beside the browser previews but separate from them. Unlike the browser
/// preview, the approval gate applies: custom runtimes are judged and the
/// unapproved ones are held back to their posters.
pub fn article_page(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
) -> Result<ArticleView, String> {
    let (_, dest) = scratch_export(
        cx,
        root_id,
        main_rel,
        Gate::Article,
        &BundleOptions {
            cancel: cx.exit_token().clone(),
            ..BundleOptions::default()
        },
    )?;
    let html = std::fs::read_to_string(&dest)
        .map_err(|e| format!("cannot read the article {}: {e}", dest.display()))?;
    let anchors = reflow::article::anchors_of(&html)
        .into_iter()
        .map(|a| ArticleAnchor {
            id: a.id,
            text: a.text,
        })
        .collect();
    Ok(ArticleView { html, anchors })
}

/// Exports `main_rel`'s last compile as one file, `index.html`, into a
/// scratch folder under the data dir (never in the project): one folder per
/// project and gate, cleared first so a failed run leaves nothing stale.
fn scratch_export(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    gate: Gate,
    opts: &BundleOptions,
) -> Result<(BundleExported, PathBuf), String> {
    let root = crate::fs::session_root(cx, root_id)?;
    let what = match gate {
        Gate::Preview => "preview",
        _ => "article",
    };
    let dir = scratch_dir(cx, &root, gate);
    if dir.starts_with(&root) || root.starts_with(&dir) {
        return Err(format!(
            "the {what} folder {} overlaps the project: refusing to write there",
            dir.display()
        ));
    }
    if dir.exists() {
        std::fs::remove_dir_all(&dir)
            .map_err(|e| format!("cannot clear the old {what} {}: {e}", dir.display()))?;
    }
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("cannot create the {what} folder {}: {e}", dir.display()))?;
    let dest = dir.join("index.html");
    let r = export_inner(
        cx,
        root_id,
        main_rel,
        &dest.to_string_lossy(),
        BundleProfile::SingleFile,
        opts,
        gate,
    );
    if r.is_err() {
        // necro-allow rust/swallowed-error: best-effort cleanup; a failure leaves the partial run, which the next run clears first
        let _ = std::fs::remove_dir_all(&dir);
    }
    Ok((r?, dest))
}

/// The scratch folder of `root`'s browser previews or in-app articles.
fn scratch_dir(cx: &Core, root: &Path, gate: Gate) -> PathBuf {
    let base = match gate {
        Gate::Preview => "bundle-previews",
        _ => "article-previews",
    };
    preview_dir(&cx.dirs().data().join(base), root)
}

/// `<base>/<first 16 hex of sha256(project root)>`: stable per project.
fn preview_dir(base: &Path, root: &Path) -> PathBuf {
    let digest = Sha256::digest(root.to_string_lossy().as_bytes());
    base.join(
        digest
            .iter()
            .take(8)
            .map(|b| format!("{b:02x}"))
            .collect::<String>(),
    )
}

/// Exports a paper bundle of `main_rel`'s last compile to `dest`, outside the
/// project. Custom runtimes are judged against the app's approvals.
pub fn export_bundle_with(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    dest: &str,
    profile: BundleProfile,
    opts: &BundleOptions,
) -> Result<BundleExported, String> {
    export_inner(cx, root_id, main_rel, dest, profile, opts, Gate::Approvals)
}

fn export_inner(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    dest: &str,
    profile: BundleProfile,
    opts: &BundleOptions,
    gate: Gate,
) -> Result<BundleExported, String> {
    let root = crate::fs::session_root(cx, root_id)?;
    let out = check_destination(cx.dirs(), &root, dest, profile)?;

    // The compiled paper is the join of sidecar and pdf; it also fails when
    // the main file was never compiled.
    let compiled = crate::widgets::read(cx, root_id, main_rel)?;
    let (list, theme) = (compiled.list(), &compiled.theme);
    // The page's CSS and the widgets' tokens come from this one theme;
    // its values are checked again as the CSS is written.
    let theme_css = theme.css()?;
    let o = crate::outputs::outputs_of(cx, root_id, main_rel)?;
    let pdf_bytes = std::fs::read(o.outdir.join(&o.pdf_name))
        .map_err(|_| format!("{main_rel} has no compiled pdf: compile it first"))?;
    let pdf = hayro::hayro_syntax::Pdf::new(pdf_bytes.clone())
        .map_err(|e| format!("cannot read the pdf of {main_rel}: {e:?}"))?;
    let pages = u32::try_from(pdf.pages().len())
        .map_err(|_| format!("the pdf of {main_rel} has too many pages"))?;
    if pages == 0 || pdf_bytes.is_empty() {
        return Err(format!("the pdf of {main_rel} has no pages"));
    }

    let mut theme_ids: BTreeSet<&str> = list.widgets.iter().map(|w| w.theme.as_str()).collect();
    if theme_ids.is_empty() {
        theme_ids.insert("house");
    }
    if theme_ids.len() > 1 {
        return Err(format!(
            "the widgets name more than one theme ({}): the paper has one",
            theme_ids.iter().copied().collect::<Vec<_>>().join(", ")
        ));
    }
    let theme_id = theme_ids.into_iter().next().unwrap_or("house").to_string();
    if theme_id != "house" {
        return Err(format!(
            "theme `{theme_id}` is not available: only the built-in house theme is in this build"
        ));
    }

    let mut plan = Plan {
        cx,
        root_id,
        main_rel,
        root: root.clone(),
        main_dir_rel: crate::fs::main_dir(main_rel),
        profile,
        theme,
        assets: BTreeMap::new(),
        warnings: Vec::new(),
        gate,
        users: BTreeMap::new(),
        runtimes: BTreeMap::new(),
        runtime_entries: Map::new(),
        kit: opts.kit.unwrap_or_else(|| crate::kit::KitSet::embedded()),
        kit_used: BTreeSet::new(),
        live: BTreeMap::new(),
        fallbacks: BTreeMap::new(),
        wasm_live: false,
        players: BTreeSet::new(),
        notes: BTreeMap::new(),
        gated: BTreeSet::new(),
    };
    plan.users = crate::widget_approval::runtime_users(&list.widgets);
    // The author's reader stylesheet comes after the theme's tokens and the
    // reader's own rules, so it can restyle both; refused, the page keeps
    // the theme alone.
    // A widget with its own plate gets its own theme on the page too.
    let plates: Map<String, Value> = list
        .widgets
        .iter()
        .filter(|w| w.plate.is_some())
        .map(|w| {
            let mut t = w.theme_for(theme).json();
            let dark = w.plate.as_deref().and_then(crate::theme::plate_mode)
                == Some(crate::theme::Mode::Dark);
            t["mode"] = Value::from(if dark { "dark" } else { "light" });
            (w.id.clone(), t)
        })
        .collect();
    let mut author_css = String::new();
    if let Some(style) = &theme.style {
        match crate::reader_style::load(cx, root_id, plan.main_dir_rel, style) {
            Ok(css) => {
                // Its tokens are already in `theme` (widgets::read); say
                // which declarations the widgets do not get.
                for why in crate::reader_style::tokens(&css).refused {
                    plan.warn(
                        BundleWarningKind::ReaderStyle,
                        format!("reader style `{style}`: {why}; widgets keep the theme's value"),
                    );
                }
                author_css = css;
            }
            Err(e) => plan.warn(BundleWarningKind::ReaderStyle, e),
        }
    }

    let stem = o
        .main_file
        .strip_suffix(".tex")
        .unwrap_or(&o.main_file)
        .to_string();
    let tex = std::fs::read_to_string(o.dir.join(&o.main_file))
        .map_err(|e| format!("cannot read {main_rel}: {e}"))?;

    let mut planned = Vec::new();
    for w in &list.widgets {
        planned.push(plan_widget(&mut plan, w, &pdf, pages)?);
    }
    for (r, (why, ids)) in std::mem::take(&mut plan.fallbacks) {
        plan.warn(BundleWarningKind::Runtime, why.warning(&r, &ids.join(", ")));
    }
    let (equations, doc_params) = (&compiled.equations, &compiled.params);
    let owners = {
        use crate::param_owners::Runs;
        let runs: Vec<_> = list
            .widgets
            .iter()
            .map(|w| match plan.live.get(&w.id) {
                Some(m) => (w, Runs::Live(m)),
                None => (w, Runs::Poster),
            })
            .collect();
        crate::param_owners::settle(&runs, doc_params)?
    };
    for why in &owners.warnings {
        plan.warn(BundleWarningKind::Runtime, why.clone());
    }
    for d in planned.iter_mut() {
        let Some(j) = d.json.as_object_mut() else {
            continue;
        };
        match owners.binds.get(&d.id) {
            Some(b) => j.insert("params".into(), Value::Object(b.clone())),
            None => j.remove("params"),
        };
        match owners.selection_binds.get(&d.id) {
            Some(b) => j.insert("selections".into(), Value::Object(b.clone())),
            None => j.remove("selections"),
        };
    }
    let single = profile == BundleProfile::SingleFile;

    // The article: the main file converted to HTML, then the reader pipeline
    // (figures, widget mounts, contents, sanitizing). Its problems are
    // reported; only a conversion that produced no HTML at all refuses.
    let scratch = Scratch::new(&o.outdir, "reader-export")?;
    let main_canon = crate::fs::resolve_in(cx, root_id, main_rel.as_str())?;
    let main_dir = main_canon
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| format!("{main_rel} has no folder"))?;
    let conversion = reflow::convert::converter(cx).convert(
        cx,
        &main_canon,
        &scratch.0.join("convert"),
        &opts.cancel,
    );
    let converted = conversion.html.map_err(|e| {
        format!("{main_rel} could not be converted to HTML, so the bundle has no article: {e}")
    })?;
    let front = front_matter(&converted, &stem, &mut plan.warnings);
    let head = head(
        &compiled.meta,
        front.abstract_text.as_deref(),
        &mut plan.warnings,
    );
    let reader_flags = compiled.reader;
    let mount_units = mounts(&list.widgets, &plan.assets, &plan.notes, &plan.gated)?;
    let article = reflow::article::build(reflow::article::Input {
        html: &converted,
        root: &main_dir,
        mode: if single {
            reflow::figures::Mode::SingleFile
        } else {
            reflow::figures::Mode::Folder {
                dir: scratch.0.clone(),
            }
        },
        graphics_paths: graphics_paths(&tex),
        paper: &compiled,
        mounts: &mount_units,
        title: &front.title,
        // `contents: off` omits the nav (not-emit), rather than hiding it.
        contents: match reader_flags.contents {
            Contents::Top => reflow::article::ContentsAt::BeforeAbstract,
            Contents::Left | Contents::Margin | Contents::Inline => {
                reflow::article::ContentsAt::AfterAbstract
            }
            Contents::Off => reflow::article::ContentsAt::Nowhere,
        },
    })?;
    plan.warnings.extend(article_warnings(
        &conversion.log,
        &conversion.errors,
        &article.issues,
    ));

    let mut paper = Map::new();
    paper.insert("title".into(), front.title.clone().into());
    paper.insert(
        "authors".into(),
        Value::Array(
            front
                .authors
                .iter()
                .map(|(n, aff)| {
                    let mut a = Map::new();
                    a.insert("name".into(), n.clone().into());
                    if !aff.is_empty() {
                        a.insert("affiliations".into(), json!(aff));
                    }
                    Value::Object(a)
                })
                .collect(),
        ),
    );
    if let Some(a) = &front.abstract_text {
        paper.insert("abstract".into(), a.clone().into());
    }
    paper.insert(
        "reader".into(),
        json!({
            "contents": reader_flags.contents.token(),
            "measure": reader_flags.measure.token(),
        }),
    );
    let cap = opts.size_cap_bytes.unwrap_or(DEFAULT_SIZE_CAP_BYTES);
    let mut manifest = Map::new();
    manifest.insert("format".into(), FORMAT.into());
    manifest.insert("formatVersion".into(), FORMAT_VERSION.into());
    manifest.insert(
        "generator".into(),
        json!({ "name": "maleficium", "version": env!("CARGO_PKG_VERSION") }),
    );
    manifest.insert(
        "source".into(),
        json!({ "digest": source_digest(&root, main_rel, profile)? }),
    );
    manifest.insert(
        "profile".into(),
        serde_json::to_value(profile).map_err(|e| e.to_string())?,
    );
    if single {
        manifest.insert("sizeCapBytes".into(), cap.into());
    }
    manifest.insert("paper".into(), Value::Object(paper));
    manifest.insert(
        "pdf".into(),
        json!({
            "path": if single { Value::Null } else { "paper.pdf".into() },
            "sha256": sha_of(&pdf_bytes),
            "bytes": pdf_bytes.len(),
            "pages": pages
        }),
    );
    manifest.insert(
        "theme".into(),
        json!({ "id": theme_id, "contractVersion": CONTRACT_VERSION }),
    );
    manifest.insert(
        "widgets".into(),
        Value::Array(planned.iter().map(|p| p.json.clone()).collect()),
    );
    if !owners.selections.is_empty() {
        manifest.insert(
            "selections".into(),
            Value::Object(owners.selections.clone()),
        );
    }
    if !owners.params.is_empty() {
        manifest.insert("params".into(), Value::Object(owners.params.clone()));
    }
    if !equations.is_empty() {
        manifest.insert(
            "equations".into(),
            equations
                .iter()
                .map(crate::liveeq::Equation::to_json)
                .collect(),
        );
    }
    if !plan.players.is_empty() {
        manifest.insert(
            "players".into(),
            json!(plan.players.iter().map(|p| p.name()).collect::<Vec<_>>()),
        );
    }
    if !plan.runtime_entries.is_empty() {
        manifest.insert(
            "runtimes".into(),
            Value::Object(std::mem::take(&mut plan.runtime_entries)),
        );
    }
    // The kit modules the widgets run, each stored once: its script's hash
    // and size, what it reads from the others, and (folder) where it sits.
    let kit = plan.kit;
    let kit_files: Vec<&crate::kit::KitModule> =
        plan.kit_used.iter().filter_map(|n| kit.get(n)).collect();
    if !kit_files.is_empty() {
        let modules: Map<String, Value> = kit_files
            .iter()
            .map(|m| {
                let mut e = Map::new();
                e.insert("sha256".into(), sha_of(m.source.as_bytes()).into());
                e.insert("bytes".into(), m.source.len().into());
                e.insert("deps".into(), json!(m.deps));
                if !single {
                    e.insert("path".into(), kit_path(&m.name).into());
                }
                (m.name.clone(), Value::Object(e))
            })
            .collect();
        manifest.insert(
            "kit".into(),
            json!({
                "version": format!("{}@{}", crate::runtimes::KIT_NAME, crate::runtimes::KIT_MAJOR),
                "modules": modules,
            }),
        );
    }
    manifest.insert(
        "assets".into(),
        Value::Object(
            plan.assets
                .iter()
                .map(|(k, a)| (k.clone(), a.record()))
                .collect(),
        ),
    );
    let manifest = Value::Object(manifest);
    validate_manifest(&manifest)?;

    // Writing starts only now: every read, hash and check above has passed.
    let stage = staging_name(&out);
    clear_stage(&stage)?;
    let mut total = 0u64;
    let manifest_text = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())? + "\n";

    // The live-equation widget, once, when some equation runs as one.
    let liveeq_doc = equations
        .iter()
        .any(|e| e.mode == crate::liveeq::Mode::Widget)
        .then(|| fold::widget_document(reader::LIVEEQ, &fold::widget_policy(None)));

    // Every frame origin some widget declared: the reader's own frame-src.
    let frames: Vec<String> = planned
        .iter()
        .flat_map(|p| p.frames.iter().cloned())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    // The video players the reader may frame: its frame-src names them too.
    let players: Vec<&str> = plan.players.iter().map(|p| p.origin()).collect();
    // The reader page: a single file carries the pdf, a folder links it.
    let page = |pdf: Option<&[u8]>, islands: &str| {
        reader::render(&reader::Reader {
            title: &front.title,
            head: &head,
            folder: pdf.is_none(),
            article: &article.html,
            measure: reader_flags.measure,
            pdf,
            islands,
            frames: &frames,
            players: &players,
            wasm: plan.wasm_live,
            theme,
            theme_css: &theme_css,
            author_css: &author_css,
            expr: !equations.is_empty() || !doc_params.is_empty(),
            plates: &plates,
            kit: !kit_files.is_empty(),
        })
    };
    let written = (|| -> Result<(), String> {
        if single {
            let mut assets = Map::new();
            for a in plan.assets.values().filter(|a| a.mode == Mode::Inline) {
                if assets.contains_key(&a.sha) {
                    continue;
                }
                let bytes = match &a.data {
                    Bytes::File(p) => read_verified(p, &a.sha)?,
                    Bytes::Mem(b) => b.clone(),
                    Bytes::None => continue,
                };
                assets.insert(
                    a.sha.clone(),
                    base64::engine::general_purpose::STANDARD
                        .encode(bytes)
                        .into(),
                );
            }
            let mut widgets: Map<String, Value> = planned
                .iter()
                .filter_map(|p| p.doc.clone().map(|d| (p.id.clone(), d.into())))
                .collect();
            if let Some(doc) = &liveeq_doc {
                widgets.insert(reader::LIVEEQ_REF.into(), doc.clone().into());
            }
            let kit_island = if kit_files.is_empty() {
                String::new()
            } else {
                let sources: Map<String, Value> = kit_files
                    .iter()
                    .map(|m| (m.name.clone(), m.source.clone().into()))
                    .collect();
                island("mfw-kit", &Value::Object(sources))
            };
            let islands = [
                island("mfw-manifest", &manifest),
                island("mfw-widgets", &Value::Object(widgets)),
                kit_island,
                island("mfw-assets", &Value::Object(assets)),
            ]
            .concat();
            let html = page(Some(&pdf_bytes), &islands);
            std::fs::write(&stage, html.as_bytes())
                .map_err(|e| format!("cannot write {}: {e}", stage.display()))?;
            total = html.len() as u64;
        } else {
            std::fs::create_dir_all(&stage)
                .map_err(|e| format!("cannot create {}: {e}", stage.display()))?;
            put(
                &stage,
                "manifest.json",
                manifest_text.as_bytes(),
                &mut total,
            )?;
            put(&stage, "paper.pdf", &pdf_bytes, &mut total)?;
            put(
                &stage,
                "theme/theme.json",
                theme_json(&theme_id).as_bytes(),
                &mut total,
            )?;
            put(&stage, "theme/theme.css", theme_css.as_bytes(), &mut total)?;
            for p in &planned {
                if let Some(doc) = &p.doc {
                    put(
                        &stage,
                        &format!("widgets/{}/index.html", p.id),
                        doc.as_bytes(),
                        &mut total,
                    )?;
                }
            }
            if let Some(doc) = &liveeq_doc {
                put(&stage, reader::LIVEEQ_ENTRY, doc.as_bytes(), &mut total)?;
            }
            for m in &kit_files {
                put(&stage, &kit_path(&m.name), m.source.as_bytes(), &mut total)?;
            }
            let mut inline = Map::new();
            let mut stored = BTreeSet::new();
            for a in plan.assets.values() {
                let bytes = match (&a.data, a.mode) {
                    (_, Mode::Remote) | (Bytes::None, _) => continue,
                    (Bytes::File(p), _) => read_verified(p, &a.sha)?,
                    (Bytes::Mem(b), _) => b.clone(),
                };
                if a.mode == Mode::Inline {
                    inline.insert(
                        a.sha.clone(),
                        base64::engine::general_purpose::STANDARD
                            .encode(&bytes)
                            .into(),
                    );
                } else if stored.insert(a.path()) {
                    put(&stage, &a.path(), &bytes, &mut total)?;
                }
            }
            let islands = [
                island("mfw-manifest", &manifest),
                if inline.is_empty() {
                    String::new()
                } else {
                    island("mfw-assets", &Value::Object(inline))
                },
            ]
            .concat();
            // The figures the article references, written by the pipeline
            // into the scratch folder (content-addressed names).
            let figures = scratch.0.join("figures");
            if figures.is_dir() {
                let entries = std::fs::read_dir(&figures)
                    .map_err(|e| format!("cannot list {}: {e}", figures.display()))?;
                for e in entries.flatten() {
                    let name = e.file_name().to_string_lossy().to_string();
                    if name.ends_with(".part") {
                        continue;
                    }
                    let bytes = std::fs::read(e.path())
                        .map_err(|err| format!("cannot read {}: {err}", e.path().display()))?;
                    put(&stage, &format!("figures/{name}"), &bytes, &mut total)?;
                }
            }
            let html = page(None, &islands);
            put(&stage, "index.html", html.as_bytes(), &mut total)?;
        }
        Ok(())
    })();
    let placed = written.and_then(|()| {
        if let Ok(m) = std::fs::symlink_metadata(&out) {
            let removed = if m.is_dir() {
                std::fs::remove_dir_all(&out)
            } else {
                std::fs::remove_file(&out)
            };
            removed.map_err(|e| format!("cannot replace {}: {e}", out.display()))?;
        }
        std::fs::rename(&stage, &out)
            .map_err(|e| format!("cannot place the bundle at {}: {e}", out.display()))
    });
    if let Err(e) = placed {
        // necro-allow rust/swallowed-error: best-effort cleanup after a failed export; a failure leaves the hidden staging entry beside the bundle
        let _ = clear_stage(&stage);
        return Err(e);
    }
    if single && total > cap {
        plan.warn(
            BundleWarningKind::SizeCap,
            format!(
                "the single-file bundle is {total} bytes, over the {cap} byte cap; it was written anyway"
            ),
        );
    }

    Ok(BundleExported {
        path: out.to_string_lossy().to_string(),
        profile,
        bytes: total,
        // Report counts: saturate rather than fail a bundle already in place.
        widgets: u32::try_from(planned.len()).unwrap_or(u32::MAX),
        assets: u32::try_from(plan.assets.len()).unwrap_or(u32::MAX),
        warnings: plan.warnings,
    })
}

/// The bus event for one export call, shared by the adapters that log it.
pub fn event(
    main_rel: &Utf8UnixPath,
    profile: BundleProfile,
    r: &Result<BundleExported, String>,
    actor: maleficium_events::Actor,
) -> maleficium_events::BusEvent {
    use maleficium_events::{AppEvent, BusEvent, EventKind, EventScope};
    let (kind, message, event) = match r {
        Ok(b) => (
            if b.warnings.is_empty() {
                EventKind::Success
            } else {
                EventKind::Warn
            },
            format!(
                "exported a {} bundle of {main_rel} to {}",
                profile_name(profile),
                b.path
            ),
            AppEvent::BundleExported {
                main: main_rel.to_owned(),
                profile,
                path: b.path.clone(),
                bytes: b.bytes,
                widgets: b.widgets,
                // An event's count: saturates.
                warnings: u32::try_from(b.warnings.len()).unwrap_or(u32::MAX),
            },
        ),
        Err(e) => (
            EventKind::Error,
            format!("bundle export of {main_rel} refused"),
            AppEvent::BundleFailed {
                main: main_rel.to_owned(),
                profile,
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

fn profile_name(p: BundleProfile) -> &'static str {
    match p {
        BundleProfile::Folder => "folder",
        BundleProfile::SingleFile => "single-file",
    }
}

#[cfg(test)]
mod tests;
