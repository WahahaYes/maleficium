//! Paper bundle export: a compiled main file and its widgets written as the layout of `notes/interactive-papers/2026-09-25-bundle-spec.md`
//! to a destination outside the project root.
//!
//! The export reads project files and the compiled output; it never fetches.
//!
//! Everything is read, hashed and checked before anything is written, and the
//! bundle is assembled in a sibling staging folder and moved into place, so a
//! refusal or a failure leaves no half-written destination.
//!
//! Widgets are folded into one inline document each in every profile (the
//! 2026-09-30 browser export spike): see [`fold`].
//!
//! A widget's page is folded once, however many figures name its folder. The
//! browser preview is the single-file export; the app's Article tab shows the
//! same page under a policy that names no host ([`article_page`]).

pub(crate) mod fold;
pub(crate) mod manifest;
mod reader;

use crate::Core;
use crate::proc::CancelToken;
use crate::reflow;
use crate::widgets::{Contents, PdfLink, Widget};
use manifest::{BundleManifest, WidgetRecord};

pub use maleficium_events::BundleProfile;

use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use ts_rs::TS;
use typed_path::Utf8UnixPath;

const CONTRACT_VERSION: u32 = 1;

/// What an export job writes.
#[derive(Debug, Clone, PartialEq)]
pub enum Export {
    /// A paper bundle at `dest`, outside the project.
    Bundle {
        dest: String,
        profile: BundleProfile,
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
            Export::Bundle { dest, profile, .. } => check_destination(&root, dest, *profile),
            Export::Preview { .. } => Ok(scratch_dir(cx, &root, false).join("index.html")),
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
            Export::Bundle { dest, profile } => {
                export_bundle(cx, root_id, main_rel, dest, *profile, cancel)
            }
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
    /// A widget's page names a file that is not there, or its folder holds
    /// one nothing names: neither is in the document.
    UnfoldedFiles,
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
    /// project, EPS, too large).
    Figure,
    /// The author's reader stylesheet was refused (a remote or escaping
    /// url(), @import, or script); the page keeps the theme alone.
    ReaderStyle,
    /// A widget has no `poster=` that can be shown: a placeholder of the same
    /// size stands in. Never refused.
    PlaceholderPoster,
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
    pub warnings: Vec<BundleWarning>,
}

/// One heading anchor of the in-app article, in document order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ArticleAnchor {
    pub id: String,
    pub text: String,
}

/// The in-app article: the reader page's bytes, its offline policy
/// included, plus the heading anchors the editor-to-article sync scrolls to.
#[derive(Debug)]
pub struct ArticleView {
    pub html: String,
    pub anchors: Vec<ArticleAnchor>,
}

pub(crate) fn hex(bytes: &[u8]) -> String {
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
/// names and compile outputs left out), each as its
/// `/`-separated relative path, a NUL, its sha256 and a newline, in path
/// order; then the profile and main file, which change the output too.
pub(crate) fn source_digest(
    root: &Path,
    main_rel: &Utf8UnixPath,
    profile: BundleProfile,
) -> Result<String, String> {
    let mut h = Sha256::new();
    for rel in crate::export::walk_sources(root)? {
        let sha = hash_file(&root.join(&rel))?;
        h.update(format!("{rel}\0{sha}\n").as_bytes());
    }
    let profile = match profile {
        BundleProfile::Folder => "folder",
        BundleProfile::SingleFile => "single-file",
    };
    h.update(format!("profile\0{profile}\nmain\0{main_rel}\n").as_bytes());
    Ok(format!("sha256:{}", hex(&h.finalize())))
}

/// Streams a file through sha256.
fn hash_file(path: &Path) -> Result<String, String> {
    let mut f =
        std::fs::File::open(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f
            .read(&mut buf)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex(&h.finalize()))
}

fn option<'a>(w: &'a Widget, key: &str) -> Option<&'a str> {
    w.options
        .iter()
        .find(|o| o.key == key)
        .map(|o| o.value.as_str())
}

// ---- paper metadata -----------------------------------------------------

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
/// as plain text, else the abstract; the language and canonical url as
/// written, an empty one as absent.
fn head(meta: &crate::widgets::Meta, abstract_text: Option<&str>) -> reader::Head {
    let description = meta
        .description
        .as_deref()
        .map(words)
        .filter(|d| !d.is_empty())
        .or_else(|| abstract_text.map(str::to_string));
    let language = meta
        .language
        .as_deref()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .unwrap_or("en")
        .to_string();
    let canonical = meta
        .canonical
        .as_deref()
        .map(tex_url)
        .filter(|c| !c.is_empty());
    reader::Head {
        language,
        description,
        canonical,
    }
}

/// Whether `file`, a path [`crate::fs::resolve_in`] gives, is hidden: its own
/// name in the project, or a folder's on the way there, starts with a dot.
/// Hidden files hold keys and history, and an exported page is public.
fn is_hidden(root: &Path, file: &Path) -> bool {
    file.strip_prefix(root).is_ok_and(|rel| {
        rel.iter()
            .any(|name| name.as_encoded_bytes().starts_with(b"."))
    })
}

/// The page of a widget's folder, as a path from the project root: a file of
/// the project that is not hidden, in a folder of its own.
fn folder_page(cx: &Core, root_id: &str, folder: &str) -> Result<String, String> {
    if folder == "." {
        return Err(
            "the project's own folder cannot be a widget: give its page a folder of its own"
                .to_string(),
        );
    }
    // Either one names another place on Windows, where the export writes the
    // page at this path.
    if folder.contains(['\\', ':']) {
        return Err(format!("{folder} has a \\ or a : in its path: rename it"));
    }
    let page = format!("{folder}/{}", fold::ENTRY);
    let root = crate::fs::session_root(cx, root_id)?;
    let outside = match crate::fs::resolve_in(cx, root_id, &page) {
        Ok(file) if is_hidden(&root, &file) => {
            return Err(format!(
                "{page} is a hidden file (a name in its path, or in what it links to, starts with a dot): rename or move the folder"
            ));
        }
        Ok(file) if file.is_file() => return Ok(page),
        Ok(_) => false,
        Err(_) => Utf8UnixPath::new(folder).starts_with("..") || root.join(&page).exists(),
    };
    Err(if outside {
        format!("{folder} is outside the project")
    } else {
        format!("there is no {page} in the project")
    })
}

/// What the export would refuse about the widgets of a compiled `paper`, in
/// its own words ([`folder_page`]): each refusal with its widget's id, in
/// reading order.
pub fn check_compiled(
    cx: &Core,
    root_id: &str,
    paper: &crate::widgets::Paper,
) -> Vec<(String, String)> {
    paper
        .widgets
        .iter()
        .filter_map(|w| {
            let why = folder_page(cx, root_id, &w.folder).err()?;
            Some((w.id.clone(), format!("widget {}: {why}", w.id)))
        })
        .collect()
}

// ---- the planner --------------------------------------------------------

struct Plan<'a> {
    cx: &'a Core,
    root_id: &'a str,
    root: PathBuf,
    warnings: Vec<BundleWarning>,
    /// Each widget folder's document, by its page's path from the project
    /// root.
    folders: BTreeMap<String, String>,
}

impl Plan<'_> {
    fn warn(&mut self, kind: BundleWarningKind, message: String) {
        self.warnings.push(BundleWarning { kind, message });
    }
}

/// Warns of what folding `folder`'s page left out: the references that name no
/// file or a hidden one, the files of its folder that nothing named, and fold
/// limits.
fn warn_folded(
    p: &mut Plan,
    folder: &str,
    folded: &fold::Folded,
    files: impl Iterator<Item = String>,
) {
    let unnamed: Vec<String> = files.filter(|f| !fold::is_metadata(f)).collect();
    let listed = |files: &BTreeSet<String>| files.iter().cloned().collect::<Vec<_>>();
    for (what, files) in [
        (
            "names files that are not in the project, so they do not load",
            listed(&folded.missing),
        ),
        (
            "names hidden files (a name in the path, or in what it links to, starts with a dot), so they do not load. Rename one only if it may be published",
            listed(&folded.hidden),
        ),
        (
            "has files the export did not carry into its page, so a script, link or frame that asks for them will not find them",
            unnamed,
        ),
    ] {
        if files.is_empty() {
            continue;
        }
        let more = match files.len().saturating_sub(8) {
            0 => String::new(),
            n => format!(" and {n} more"),
        };
        let shown = files[..files.len().min(8)].join(", ");
        p.warn(
            BundleWarningKind::UnfoldedFiles,
            format!("{folder} {what}: {shown}{more}"),
        );
    }
    for n in &folded.notes {
        p.warn(BundleWarningKind::FoldLimit, format!("{folder}: {n}"));
    }
}

/// Folds the page of a widget's folder, unless a widget before it named the
/// same folder. A file it names is any file of the project but a hidden one.
fn plan_folder(p: &mut Plan, folder: &str) -> Result<(), String> {
    let page = folder_page(p.cx, p.root_id, folder)?;
    if p.folders.contains_key(&page) {
        return Ok(());
    }
    let (cx, root_id, root) = (p.cx, p.root_id, &p.root);
    let folded = fold::inline(&page, &|path, most| {
        let file = crate::fs::resolve_in(cx, root_id, path).map_err(|_| fold::NotRead::Missing)?;
        if is_hidden(root, &file) {
            return Err(fold::NotRead::Hidden);
        }
        // A pipe or a device would hold the export up.
        if !file.is_file() {
            return Err(fold::NotRead::Missing);
        }
        let mut bytes = Vec::new();
        std::fs::File::open(file)
            .and_then(|file| file.take(most).read_to_end(&mut bytes))
            .map_err(|_| fold::NotRead::Missing)?;
        Ok(bytes)
    })?;
    let unnamed = crate::export::walk_sources(&p.root.join(folder))?
        .into_iter()
        .filter(|f| !folded.named.contains(&format!("{folder}/{f}")));
    warn_folded(p, folder, &folded, unnamed);
    p.folders.insert(page, fold::widget_document(&folded.html));
    Ok(())
}

fn plan_widget(p: &mut Plan, w: &Widget) -> Result<WidgetRecord, String> {
    plan_folder(p, &w.folder).map_err(|e| format!("widget {}: {e}", w.id))?;
    Ok(WidgetRecord {
        id: w.id.clone(),
        folder: w.folder.clone(),
        fragment: option(w, "options").map(str::to_string),
        label: w.label.clone(),
        figure: w.figure.clone(),
        alt: w.alt.clone(),
    })
}

// ---- the theme ------------------------------------------------------------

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

// ---- writing ------------------------------------------------------------

/// Serializes JSON for a `<script type="application/json">` island: `<` is
/// escaped so no string can close the element.
fn island(id: &str, v: &impl Serialize) -> String {
    let s = serde_json::to_string(v)
        .unwrap_or_default()
        .replace('<', "\\u003c");
    format!("<script type=\"application/json\" id=\"{id}\">{s}</script>")
}

/// Each widget's mount unit.
fn mounts(list: &[Widget]) -> Vec<reflow::article::Mount<'_>> {
    list.iter()
        .map(|w| reflow::article::Mount {
            id: &w.id,
            figure: w.figure.as_deref(),
            label: w.label.as_deref(),
            alt: &w.alt,
            width: w.width,
            height: w.height,
            // At the full line it is the column's own width.
            fraction: author_width(w)
                .map(|pt| pt / w.line_width)
                .filter(|f| *f < 0.995),
            folder: &w.folder,
            options: option(w, "options").unwrap_or_default(),
            poster: match crate::papers::no_poster(w) {
                Some(why) => Err(why),
                None => Ok(w.poster.as_deref().unwrap_or_default()),
            },
        })
        .collect()
}

/// The author's `width=` in points: the package canonicalizes it through a
/// length, so a well-formed one ends in `pt`. Anything else is no width,
/// never a failure.
fn author_width(w: &Widget) -> Option<f64> {
    option(w, "width")?
        .strip_suffix("pt")?
        .parse::<f64>()
        .ok()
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
            Issue::Poster { widget, why } => BundleWarning {
                kind: BundleWarningKind::PlaceholderPoster,
                message: format!("widget {widget} shows a placeholder: {why}"),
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

/// Writes `rel` of a folder export. A widget's folder may have the path of
/// another file the export writes, which is refused.
fn put(root: &Path, rel: &str, bytes: &[u8], total: &mut u64) -> Result<(), String> {
    use std::io::ErrorKind::{AlreadyExists, NotADirectory};
    let p = root.join(rel);
    p.parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::File::create_new(&p)?.write_all(bytes))
        .map_err(|e| {
            // Windows denies access to a file where a folder is.
            if matches!(e.kind(), AlreadyExists | NotADirectory) || p.is_dir() {
                format!("the export has two files at {rel}: rename the widget's folder")
            } else {
                format!("cannot write {}: {e}", p.display())
            }
        })?;
    *total += bytes.len() as u64;
    Ok(())
}

/// How much of a page [`is_earlier_bundle`] reads: the exporter writes the
/// generator ahead of the title, so an export holds it well within this.
const HEAD_BYTES: u64 = 64 * 1024;

/// Whether `dir` holds an earlier export: the only non-empty folder an
/// export replaces, deleting all that is in it. Its `index.html` is a file,
/// not a link, whose head has one generator, [`reader::GENERATOR`] of some
/// version.
fn is_earlier_bundle(dir: &Path) -> bool {
    let page = dir.join("index.html");
    if !std::fs::symlink_metadata(&page).is_ok_and(|m| m.is_file()) {
        return false;
    }
    let mut start = Vec::new();
    let read = std::fs::File::open(page).and_then(|f| f.take(HEAD_BYTES).read_to_end(&mut start));
    if read.is_err() {
        return false;
    }
    let doc = dom_query::Document::from(String::from_utf8_lossy(&start).as_ref());
    let generators: Vec<_> = doc
        .select("html > head > meta[name=generator i]")
        .iter()
        .map(|m| m.attr("content").unwrap_or_default())
        .collect();
    match generators.as_slice() {
        [one] => one
            .strip_prefix(reader::GENERATOR)
            .is_some_and(|version| version.starts_with(' ')),
        _ => false,
    }
}

/// What an export may do at `dest` before anything is written.
fn check_destination(root: &Path, dest: &str, profile: BundleProfile) -> Result<PathBuf, String> {
    let out = crate::export::destination(root, dest)?;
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
                        "export destination is not empty, and its index.html does not say that Maleficium exported it: {}. Pass a path that does not exist yet (it is created). If the folder is an export of an older version, delete it first",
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

/// The browser preview: the single-file bundle of `main_rel`'s last compile.
/// The caller decides whether to open it; `cancel` kills the HTML conversion.
pub fn preview_bundle(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    cancel: &CancelToken,
) -> Result<BundleExported, String> {
    scratch_export(cx, root_id, main_rel, false, cancel).map(|(r, _)| r)
}

/// The page of the app's Article tab: the single-file bundle of
/// `main_rel`'s last compile without the PDF link, under the policy that
/// names no host ([`fold::ARTICLE_TAB_POLICY`]), since the tab runs a
/// project's widgets without asking.
pub fn article_page(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
) -> Result<ArticleView, String> {
    let (_, dest) = scratch_export(cx, root_id, main_rel, true, cx.exit_token())?;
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
/// project for the previews and one for the Article tab, cleared first so a
/// failed run leaves nothing stale.
fn scratch_export(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    article_tab: bool,
    cancel: &CancelToken,
) -> Result<(BundleExported, PathBuf), String> {
    let root = crate::fs::session_root(cx, root_id)?;
    let what = if article_tab { "article" } else { "preview" };
    let dir = scratch_dir(cx, &root, article_tab);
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
        cancel,
        article_tab,
    );
    if r.is_err() {
        // necro-allow rust/swallowed-error: best-effort cleanup; a failure leaves the partial run, which the next run clears first
        let _ = std::fs::remove_dir_all(&dir);
    }
    Ok((r?, dest))
}

/// The scratch folder of `root`'s browser previews or in-app articles.
fn scratch_dir(cx: &Core, root: &Path, article_tab: bool) -> PathBuf {
    let base = if article_tab {
        "article-previews"
    } else {
        "bundle-previews"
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
/// project. `cancel` kills the HTML conversion; the export then fails as
/// cancelled.
pub fn export_bundle(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    dest: &str,
    profile: BundleProfile,
    cancel: &CancelToken,
) -> Result<BundleExported, String> {
    export_inner(cx, root_id, main_rel, dest, profile, cancel, false)
}

fn export_inner(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    dest: &str,
    profile: BundleProfile,
    cancel: &CancelToken,
    article_tab: bool,
) -> Result<BundleExported, String> {
    let root = crate::fs::session_root(cx, root_id)?;
    let out = check_destination(&root, dest, profile)?;

    // The compiled paper and its pdf; reading them fails when the main file
    // was never compiled. Both are read under the outputs flock, so a compile
    // of the same main cannot write them mid-read.
    let o = crate::outputs::outputs_of(cx, root_id, main_rel)?;
    let (compiled, pdf_bytes) = {
        let _lock = crate::compile::lock_outputs(&o, cancel, &mut || {})?
            .ok_or_else(|| String::from("export cancelled"))?;
        let compiled = crate::widgets::read(cx, root_id, main_rel)?;
        let pdf_bytes = std::fs::read(o.outdir.join(&o.pdf_name))
            .map_err(|_| format!("{main_rel} has no compiled pdf: compile it first"))?;
        (compiled, pdf_bytes)
    };
    let (list, theme) = (compiled.list(), &compiled.theme);
    // The page's CSS and the widgets' tokens come from this one theme;
    // its values are checked again as the CSS is written.
    let theme_css = theme.css()?;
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
        root: root.clone(),
        warnings: Vec::new(),
        folders: BTreeMap::new(),
    };
    // The author's reader stylesheet comes after the theme's tokens and the
    // reader's own rules, so it can restyle both; refused, the page keeps
    // the theme alone.
    let mut author_css = String::new();
    if let Some(style) = &theme.style {
        match crate::reader_style::load(cx, root_id, crate::fs::main_dir(main_rel), style) {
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

    let mut planned = Vec::new();
    for w in &list.widgets {
        planned.push(plan_widget(&mut plan, w)?);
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
    let conversion =
        reflow::convert::converter(cx).convert(cx, &main_canon, &scratch.0.join("convert"), cancel);
    let converted = conversion.html.map_err(|e| {
        format!("{main_rel} could not be converted to HTML, so the bundle has no article: {e}")
    })?;
    let front = front_matter(&converted, &stem, &mut plan.warnings);
    let head = head(&compiled.meta, front.abstract_text.as_deref());
    let reader_flags = compiled.reader;
    // The in-app article's frame cannot download, so it shows no pdf link
    // and carries no pdf; the manifest keeps the author's flag.
    let pdf_link = if article_tab {
        PdfLink::Off
    } else {
        reader_flags.pdf_link
    };
    let mount_units = mounts(&list.widgets);
    let article = reflow::article::build(reflow::article::Input {
        html: &converted,
        root: &root,
        main_dir: &main_dir,
        mode: if single {
            reflow::figures::Mode::SingleFile
        } else {
            reflow::figures::Mode::Folder {
                dir: scratch.0.clone(),
            }
        },
        paper: &compiled,
        mounts: &mount_units,
        // `contents: off` omits the nav (not-emit), rather than hiding it.
        contents: match reader_flags.contents {
            Contents::Top => reflow::article::ContentsAt::BeforeAbstract,
            Contents::Left | Contents::Margin | Contents::Inline => {
                reflow::article::ContentsAt::AfterAbstract
            }
            Contents::Off => reflow::article::ContentsAt::Nowhere,
        },
        pdf_link,
    })?;
    plan.warnings.extend(article_warnings(
        &conversion.log,
        &conversion.errors,
        &article.issues,
    ));

    let paper = manifest::Paper {
        title: front.title.clone(),
        authors: front
            .authors
            .iter()
            .map(|(name, affiliations)| manifest::Author {
                name: name.clone(),
                affiliations: affiliations.clone(),
            })
            .collect(),
        abstract_text: front.abstract_text.clone(),
        reader: manifest::ReaderRecord {
            contents: reader_flags.contents,
            measure: reader_flags.measure,
            pdf_link: reader_flags.pdf_link,
        },
    };
    let manifest = BundleManifest {
        format: manifest::Format::PaperBundle,
        format_version: manifest::FORMAT_VERSION,
        generator: manifest::Generator {
            name: manifest::GeneratorName::Maleficium,
            version: env!("CARGO_PKG_VERSION").to_string(),
        },
        source: manifest::Source {
            digest: source_digest(&root, main_rel, profile)?,
        },
        profile,
        paper,
        pdf: manifest::Pdf {
            path: (!single).then(|| "paper.pdf".to_string()),
            sha256: sha_of(&pdf_bytes),
            bytes: pdf_bytes.len() as u64,
            pages,
        },
        theme: manifest::ThemeRecord {
            id: theme_id.clone(),
            contract_version: CONTRACT_VERSION,
        },
        widgets: planned,
    };

    // Writing starts only now: every read, hash and check above has passed.
    let stage = staging_name(&out);
    clear_stage(&stage)?;
    let mut total = 0u64;
    let manifest_text = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())? + "\n";

    // The reader page: a single file carries the pdf, a folder links it.
    let page = |pdf: Option<&[u8]>, islands: &str| {
        reader::render(&reader::Reader {
            title: &front.title,
            head: &head,
            article: &article.html,
            contents: reader_flags.contents,
            measure: reader_flags.measure,
            pdf,
            pdf_link,
            islands,
            article_tab,
            theme,
            theme_css: &theme_css,
            author_css: &author_css,
        })
    };
    let written = (|| -> Result<(), String> {
        if single {
            let islands = [
                island("mfw-manifest", &manifest),
                island("mfw-widgets", &plan.folders),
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
            for (page, doc) in &plan.folders {
                put(&stage, page, doc.as_bytes(), &mut total)?;
            }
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
            let html = page(None, &island("mfw-manifest", &manifest));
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
    Ok(BundleExported {
        path: out.to_string_lossy().to_string(),
        profile,
        bytes: total,
        // Report counts: saturate rather than fail a bundle already in place.
        widgets: u32::try_from(list.widgets.len()).unwrap_or(u32::MAX),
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
