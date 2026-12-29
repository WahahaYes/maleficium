//! Paper bundle export: a compiled main file as a page that holds its
//! widgets, written to a destination outside the project root as a folder
//! (the page, `paper.pdf`, `figures/` and each widget folder's page) or as
//! one file.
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
//! A widget's page is folded once, however many figures name its folder.
//!
//! The app keeps the single-file export of each main file's last compile
//! ([`Export::Page`]): the browser preview opens it, where it loads itself
//! again once a later compile replaced it, and the Article tab shows it
//! ([`article_view`]).

pub(crate) mod fold;
mod reader;

use crate::reflow;
use crate::widgets::{Contents, Widget};
use mfw_project::engine::EngineCfg;
use mfw_project::export::{self, Refusal};
use mfw_project::proc::{self, CancelToken};
use mfw_project::tex::Install;
use mfw_project::{Project, guard, outputs};
use mfw_structure::SHELL_ESCAPE_PACKAGES;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use ts_rs::TS;
use typed_path::Utf8UnixPath;

/// The form an exported paper bundle takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, TS)]
#[serde(rename_all = "kebab-case")]
pub enum BundleProfile {
    /// A folder, to host as a static site.
    Folder,
    /// One html file that holds everything.
    SingleFile,
}

impl BundleProfile {
    /// Its name as serialized.
    pub fn name(self) -> &'static str {
        match self {
            BundleProfile::Folder => "folder",
            BundleProfile::SingleFile => "single-file",
        }
    }
}

/// Where a paper bundle goes.
#[derive(Debug, Clone, PartialEq)]
pub struct BundleDest {
    /// An absolute path outside the project.
    pub path: String,
    pub profile: BundleProfile,
    /// Whether it may take the place of a file or an earlier bundle there.
    pub overwrite: bool,
}

/// What to export of a compiled paper.
#[derive(Debug, Clone, PartialEq)]
pub enum Export {
    /// A paper bundle.
    Bundle(BundleDest),
    /// The page of the last compile, in the app's own folder.
    Page(PageFor),
}

/// Who a page is made for. A job made for several is for the last of them here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PageFor {
    /// Nobody yet: the compile that just ended left a new PDF.
    Compile,
    /// The Article tab, or whoever asked where the page is.
    Reader,
    /// The default browser, which then opens it.
    Browser,
}

impl Export {
    /// Where the export of `main_rel` writes (checked).
    pub fn dest(&self, p: &Project, main_rel: &Utf8UnixPath) -> Result<PathBuf, Refusal> {
        match self {
            Export::Bundle(dest) => check_destination(p.root(), dest),
            Export::Page(_) => Ok(page_dir(p, main_rel)?.join(PAGE)),
        }
    }

    /// Exports `main_rel`'s last compile. `cancel` kills its conversion, or
    /// the install of the TeX files before it, which `on` is told of.
    /// Returns when the compiled pdf it read was written too, where the
    /// platform tells.
    pub fn run(
        &self,
        p: &Project,
        engine: &EngineCfg,
        main_rel: &Utf8UnixPath,
        cancel: &CancelToken,
        on: &mut dyn FnMut(Install<'_>),
    ) -> Result<(BundleExported, Option<SystemTime>), String> {
        match self {
            Export::Bundle(dest) => export_with(p, engine, main_rel, dest, cancel, None, on)
                .map(|(exported, written, _)| (exported, written)),
            Export::Page(whom) => {
                let r = page(p, engine, main_rel, cancel, on)?;
                if *whom == PageFor::Browser {
                    let path = &r.0.path;
                    proc::open_outside(path)
                        .map_err(|e| format!("cannot open {path} in the browser: {e}"))?;
                }
                Ok(r)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum BundleWarningKind {
    /// The compiled PDF behind the page is older than the last compile.
    EarlierCompile,
    /// A widget's page names a file that is not there, or its folder holds
    /// one nothing names: neither is in the document.
    UnfoldedFiles,
    /// Another folding limit (module imports, css `@import`, oversized file).
    FoldLimit,
    /// The article has no title.
    Metadata,
    /// The conversion to HTML reported errors (its log, or raw TeX latexml
    /// left inline); the article was still produced.
    Conversion,
    /// The article's widget placeholders and the compile's widget sidecar
    /// disagree; the widgets are listed at the end of the article.
    WidgetJoin,
    /// A figure the article shows as a placeholder (missing, EPS,
    /// too large).
    Figure,
    /// The author's reader stylesheet was refused (a remote
    /// url(), @import, or script); the page keeps the theme alone.
    ReaderStyle,
    /// A widget has no `poster=` that can be shown: a placeholder of the same
    /// size stands in. Never refused.
    PlaceholderPoster,
    /// The folder export this one replaced could not be deleted whole.
    LeftoverFolder,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct BundleWarning {
    pub kind: BundleWarningKind,
    pub message: String,
}

/// What an export wrote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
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

/// The in-app article: the reader page's bytes and the heading anchors the
/// editor-to-article sync scrolls to.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ArticleView {
    pub html: String,
    pub anchors: Vec<ArticleAnchor>,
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

/// Title and abstract of the converted article (latexml's
/// `ltx_title_document` and `ltx_abstract`), notes left out. A missing title
/// gets a named default and a warning.
fn front_matter(html: &str, stem: &str, warnings: &mut Vec<BundleWarning>) -> FrontMatter {
    let doc = dom_query::Document::from(html);
    doc.select(".ltx_note, .ltx_pubnotes, .ltx_title_abstract")
        .remove();
    let title = Some(words(&doc.select(".ltx_title_document").text()))
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| {
            warnings.push(BundleWarning {
                kind: BundleWarningKind::Metadata,
                message: format!(
                    "the article has no title: the page's title is the file name `{stem}`"
                ),
            });
            stem.to_string()
        });
    let abstract_text =
        Some(words(&doc.select(".ltx_abstract").first().text())).filter(|a| !a.is_empty());
    FrontMatter {
        title,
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

/// The address in the export of the widget folder `folder`, named from the
/// project `root` and holding a page: the same path, or the folder's own name
/// when it is outside the project.
fn folder_address<'a>(root: &Path, folder: &'a str) -> Result<&'a str, String> {
    let path = Utf8UnixPath::new(folder);
    let name = path
        .file_name()
        .ok_or("a widget needs a folder with a name of its own: put its page in one")?;
    let outside = Path::new(folder).has_root() || path.starts_with("..");
    let address = if outside { name } else { folder };
    // Either one names another place on Windows, where the export writes the
    // page at this path.
    if address.contains(['\\', ':']) {
        return Err(format!("{folder} has a \\ or a : in its path: rename it"));
    }
    let page = format!("{folder}/{}", fold::ENTRY);
    if !root.join(&page).is_file() {
        return Err(format!("there is no {page}"));
    }
    Ok(address)
}

/// What the export would refuse about the widgets of a compiled `paper`, in
/// its own words ([`folder_address`]): each refusal with its widget's id, in
/// reading order.
pub(crate) fn check_compiled(root: &Path, paper: &crate::widgets::Paper) -> Vec<(String, String)> {
    paper
        .widgets
        .iter()
        .filter_map(|w| {
            let why = folder_address(root, &w.folder).err()?;
            Some((w.id.clone(), format!("widget {}: {why}", w.id)))
        })
        .collect()
}

// ---- the planner --------------------------------------------------------

struct Plan {
    root: PathBuf,
    warnings: Vec<BundleWarning>,
    /// The widget folders planned so far, by address in the export.
    folders: BTreeMap<String, String>,
    /// Each one's document, by its page's address.
    pages: BTreeMap<String, String>,
    /// The files read so far, by canonical path.
    files: Vec<PathBuf>,
}

impl Plan {
    fn warn(&mut self, kind: BundleWarningKind, message: String) {
        self.warnings.push(BundleWarning { kind, message });
    }
}

/// Warns of what folding `folder`'s page left out: the references that name no
/// file, the files of its folder that nothing named, and fold limits.
fn warn_folded(
    p: &mut Plan,
    folder: &str,
    folded: &fold::Folded,
    files: impl Iterator<Item = String>,
) {
    let unnamed: Vec<String> = files.filter(|f| !fold::is_metadata(f)).collect();
    for (what, files) in [
        (
            "names files that are not there, so they do not load",
            folded.missing.iter().cloned().collect(),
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

/// Folds the page of the widget folder `folder`, unless a widget before it named
/// the same one, and returns its address. The page may name any file.
fn plan_folder(p: &mut Plan, folder: &str) -> Result<String, String> {
    let address = folder_address(&p.root, folder)?.to_string();
    match p.folders.get(&address) {
        Some(planned) if planned == folder => return Ok(address),
        Some(planned) => {
            return Err(format!(
                "{folder} and {planned} would both be {address} in the export: rename one"
            ));
        }
        None => {}
    }
    let root = &p.root;
    let folded = fold::inline(&format!("{folder}/{}", fold::ENTRY), &|path, most| {
        let file = root.join(path);
        // A pipe or a device would hold the export up.
        if !file.is_file() {
            return None;
        }
        let mut bytes = Vec::new();
        std::fs::File::open(file)
            .and_then(|file| file.take(most).read_to_end(&mut bytes))
            .ok()?;
        Some(bytes)
    })?;
    p.files
        .extend(folded.named.iter().map(|f| guard::resolved(&root.join(f))));
    // A folder that cannot be listed whole gets no warning of its files.
    let unnamed = export::walk_sources(&p.root.join(folder))
        .unwrap_or_default()
        .into_iter()
        .filter(|f| !folded.named.contains(&format!("{folder}/{f}")));
    warn_folded(p, folder, &folded, unnamed);
    let page = format!("{address}/{}", fold::ENTRY);
    p.pages.insert(page, fold::widget_document(&folded.html));
    p.folders.insert(address.clone(), folder.to_string());
    Ok(address)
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
            poster: match crate::diagnostics::no_poster(w) {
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
pub struct Scratch(PathBuf);

impl Scratch {
    /// A fresh `<parent>/<prefix>-<pid>-<n>` holding an empty `convert/`.
    pub fn new(parent: &Path, prefix: &str) -> Result<Scratch, String> {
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

    pub fn path(&self) -> &Path {
        &self.0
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

/// The package that needs shell escape, if a missing bundle file is one. The
/// converter never enables it.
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
                message: mfw_structure::missing_package_text(&file),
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

/// Whether `dir` holds an earlier folder export: the only non-empty folder an
/// export replaces, deleting all that is in it. Its `index.html` is a file,
/// not a link, whose head has one generator: [`reader::GENERATOR`], a version
/// and [`reader::FOLDER_MARK`]. A single file saved under that name lacks the
/// mark.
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
            .and_then(|rest| rest.strip_suffix(reader::FOLDER_MARK))
            .is_some_and(|version| version.starts_with(' ')),
        _ => false,
    }
}

/// What an export may do at `dest` before anything is written.
fn check_destination(root: &Path, dest: &BundleDest) -> Result<PathBuf, Refusal> {
    let ext = match dest.profile {
        BundleProfile::SingleFile => Some(".html"),
        BundleProfile::Folder => None,
    };
    let out = export::destination(root, &dest.path, ext)?;
    if guard::within(root, &out)? {
        return Err(String::from(
            "export destination contains the project: choose a folder outside it",
        )
        .into());
    }
    check_replaceable(&out, dest)?;
    Ok(out)
}

/// Whether an export may take the place of what is at `out` now, if anything
/// is; `Err` says why not. An empty folder holds nothing to overwrite.
fn check_replaceable(out: &Path, dest: &BundleDest) -> Result<(), Refusal> {
    match std::fs::symlink_metadata(out) {
        Err(_) => {}
        Ok(m) => match dest.profile {
            BundleProfile::SingleFile => {
                if m.is_dir() {
                    return Err(format!(
                        "export destination is a folder: {}. The single-file profile writes one html file: pass a file path, such as {}",
                        out.display(),
                        out.join("paper.html").display()
                    )
                    .into());
                }
                export::check_overwrite(out, dest.overwrite)?;
            }
            _ => {
                if !m.is_dir() {
                    return Err(format!(
                        "export destination is a file: {}. The {} profile writes a folder: pass a path that does not exist yet (it is created) or an earlier bundle to replace",
                        out.display(),
                        dest.profile.name()
                    )
                    .into());
                }
                let empty = std::fs::read_dir(out)
                    .map_err(|e| format!("cannot list {}: {e}", out.display()))?
                    .next()
                    .is_none();
                if empty {
                    return Ok(());
                }
                if !is_earlier_bundle(out) {
                    return Err(format!(
                        "export destination is not empty, and its index.html is not the page of a folder export by Maleficium: {}. Pass a path that does not exist yet (it is created). If the folder is an export of an older version, delete it first",
                        out.display()
                    )
                    .into());
                }
                export::check_overwrite(out, dest.overwrite)?;
            }
        },
    }
    Ok(())
}

/// Refuses, whatever `overwrite` says, a destination `out` that is one of
/// `files`, which the export read, or a folder that holds one.
fn check_sources(out: &Path, files: &[PathBuf]) -> Result<(), String> {
    for file in files {
        if guard::within(file, out)? {
            return Err(format!(
                "the paper uses {}, which the export would replace: choose another destination",
                file.display()
            ));
        }
    }
    Ok(())
}

/// Puts the finished bundle at `stage` in the place of what is at `out`,
/// which may have changed since the export began: it is checked again first. A
/// folder there is moved aside and deleted once the bundle is in; what cannot be
/// deleted is returned. It is moved back when the bundle cannot go in, or when
/// one of `used`, the project and the files the export read, went with it: a
/// share can hide that a folder holds them.
fn place(
    stage: &Path,
    out: &Path,
    dest: &BundleDest,
    used: &[PathBuf],
) -> Result<Option<PathBuf>, String> {
    check_replaceable(out, dest)?;
    let not_placed = |e| format!("cannot place the bundle at {}: {e}", out.display());
    if !out.is_dir() {
        return std::fs::rename(stage, out)
            .map(|()| None)
            .map_err(not_placed);
    }
    let used: Vec<_> = used.iter().filter(|path| path.exists()).collect();
    let aside = export::hidden_beside(out, "old");
    std::fs::rename(out, &aside).map_err(|e| format!("cannot replace {}: {e}", out.display()))?;
    let placed = match used.iter().find(|path| !path.exists()) {
        Some(path) => Err(format!(
            "export destination holds {}, which the paper uses: choose another destination",
            path.display()
        )),
        None => std::fs::rename(stage, out).map_err(not_placed),
    };
    if let Err(e) = placed {
        return Err(match std::fs::rename(&aside, out) {
            Ok(()) => e,
            Err(_) => format!("{e}. What was there is at {}", aside.display()),
        });
    }
    Ok(std::fs::remove_dir_all(&aside).err().map(|_| aside))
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

/// What a page's folder holds: the page, the script an open page reads to learn
/// which one is there now, and its [`Kept`].
const PAGE: &str = "index.html";
const VERSION: &str = "version.js";
const KEPT: &str = "page.json";

/// The page in a folder, and what it was made from.
#[derive(Serialize, Deserialize)]
struct Kept {
    /// The app's version.
    app: String,
    /// When the PDF was written, and when the page was begun ([`nanos`]).
    pdf: Option<u64>,
    begun: u64,
    /// The files the page names, but for the PDF and the LaTeX sources, and
    /// whether each was there.
    files: Vec<(PathBuf, bool)>,
    exported: BundleExported,
}

/// Nanoseconds since 1970.
fn nanos(at: SystemTime) -> Option<u64> {
    let since = at.duration_since(SystemTime::UNIX_EPOCH).ok()?;
    u64::try_from(since.as_nanos()).ok()
}

/// When the file at `path` was last written, where the platform tells.
fn written_at(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// The page in `dir`, when this version of the app made it of the PDF written
/// at `pdf` and no file it names was written, added or removed since.
fn kept(dir: &Path, pdf: Option<SystemTime>) -> Option<BundleExported> {
    let text = std::fs::read_to_string(dir.join(KEPT)).ok()?;
    let kept: Kept = serde_json::from_str(&text).ok()?;
    let page = dir.join(PAGE);
    let of_this =
        kept.app == env!("CARGO_PKG_VERSION") && pdf.is_some() && kept.pdf == pdf.and_then(nanos);
    let same = |(file, there): &(PathBuf, bool)| match written_at(file) {
        Some(at) => *there && nanos(at).is_some_and(|at| at < kept.begun),
        None => !there,
    };
    (of_this && page.is_file() && kept.files.iter().all(same)).then(|| BundleExported {
        path: page.to_string_lossy().into_owned(),
        ..kept.exported
    })
}

/// `<data dir>/pages/<project id>/<main file>`.
fn page_dir(p: &Project, main_rel: &Utf8UnixPath) -> Result<PathBuf, String> {
    let main = mfw_project::structure::main_of(p, main_rel)?;
    let of_project = p.dirs().data().join("pages").join(p.id().to_string());
    Ok(of_project.join(main.as_str()))
}

/// The page of `main_rel`'s last compile: the one in its folder when that
/// compile's and its files are as they were, else a new one in its place. A
/// failure leaves the page there is.
fn page(
    p: &Project,
    engine: &EngineCfg,
    main_rel: &Utf8UnixPath,
    cancel: &CancelToken,
    on: &mut dyn FnMut(Install<'_>),
) -> Result<(BundleExported, Option<SystemTime>), String> {
    let (root, dir) = (p.root(), page_dir(p, main_rel)?);
    let o = outputs::outputs_of(p, main_rel)?;
    let written = written_at(&o.outdir.join(&o.pdf_name));
    if let Some(there) = kept(&dir, written) {
        return Ok((there, written));
    }
    if guard::within(&dir, root)? || guard::within(root, &dir)? {
        return Err(format!(
            "the page folder {} overlaps the project: refusing to write there",
            dir.display()
        ));
    }
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("cannot create the page folder {}: {e}", dir.display()))?;
    let dest = BundleDest {
        path: dir.join(PAGE).to_string_lossy().into_owned(),
        profile: BundleProfile::SingleFile,
        overwrite: true,
    };
    let begun = nanos(SystemTime::now()).ok_or("the computer's clock is before 1970")?;
    let version = begun.to_string();
    let live = Some(version.as_str());
    let (exported, written, files) = export_with(p, engine, main_rel, &dest, cancel, live, on)?;
    let kept = Kept {
        app: env!("CARGO_PKG_VERSION").to_owned(),
        pdf: written.and_then(nanos),
        begun,
        files: files.into_iter().map(|f| (f.clone(), f.exists())).collect(),
        exported,
    };
    let record = serde_json::to_string(&kept).map_err(|e| e.to_string())?;
    // An open page loads itself again on the script: it comes last.
    let script = format!("mfwPage(\"{version}\");\n");
    for (name, text) in [(KEPT, record), (VERSION, script)] {
        let path = dir.join(name);
        std::fs::write(&path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    }
    Ok((kept.exported, written))
}

/// The page `exported` for the app's Article tab.
pub fn article_view(exported: &BundleExported) -> Result<ArticleView, String> {
    let page = &exported.path;
    let html = std::fs::read_to_string(page)
        .map_err(|e| format!("cannot read the article {page}: {e}"))?;
    let anchors = reflow::article::anchors_of(&html)
        .into_iter()
        .map(|a| ArticleAnchor {
            id: a.id,
            text: a.text,
        })
        .collect();
    Ok(ArticleView { html, anchors })
}

/// Exports a paper bundle of `main_rel`'s last compile to `dest`, outside the
/// project. `cancel` kills the HTML conversion; the export then fails as
/// cancelled. A single file without the PDF link carries no PDF. A page with a
/// `version` follows the one that takes its place ([`Export::Page`]). Returns
/// the files it read too, but for the PDF and the LaTeX sources.
fn export_with(
    p: &Project,
    engine: &EngineCfg,
    main_rel: &Utf8UnixPath,
    dest: &BundleDest,
    cancel: &CancelToken,
    version: Option<&str>,
    on: &mut dyn FnMut(Install<'_>),
) -> Result<(BundleExported, Option<SystemTime>, Vec<PathBuf>), String> {
    let out = check_destination(p.root(), dest)?;
    let profile = dest.profile;

    // The compiled paper and its pdf; reading them fails when the main file
    // was never compiled. Both are read under the outputs flock, so a compile
    // of the same main cannot replace them mid-read.
    let o = outputs::outputs_of(p, main_rel)?;
    let (compiled, (pdf_bytes, pdf_written)) = {
        let _lock = outputs::lock(&o, cancel, &mut || {})?
            .ok_or_else(|| String::from("export cancelled"))?;
        let compiled = crate::widgets::read(p, main_rel)?;
        let pdf = outputs::read_pdf(&o, main_rel)?;
        (compiled, pdf)
    };
    let (mut widgets, theme) = (compiled.widgets.clone(), &compiled.theme);
    // The theme's values are checked again as the CSS is written.
    let theme_css = theme.css()?;

    let mut plan = Plan {
        root: p.root().to_path_buf(),
        warnings: Vec::new(),
        folders: BTreeMap::new(),
        pages: BTreeMap::new(),
        files: Vec::new(),
    };
    // The author's reader stylesheet comes after the theme's tokens and the
    // reader's own rules, so it can restyle both; refused, the page keeps
    // the theme alone.
    let mut author_css = String::new();
    if let Some(style) = &theme.style {
        let main_dir = mfw_project::fs::main_dir(main_rel).as_str();
        match crate::reader_style::load(p.root(), main_dir, style, &mut plan.files) {
            Ok(css) => author_css = css,
            Err(e) => plan.warn(BundleWarningKind::ReaderStyle, e),
        }
    }

    let stem = o
        .main_file
        .strip_suffix(".tex")
        .unwrap_or(&o.main_file)
        .to_string();

    for w in &mut widgets {
        w.folder =
            plan_folder(&mut plan, &w.folder).map_err(|e| format!("widget {}: {e}", w.id))?;
    }
    let single = profile == BundleProfile::SingleFile;

    // The article: the main file converted to HTML, then the reader pipeline
    // (figures, widget mounts, contents). Its problems are
    // reported; only a conversion that produced no HTML at all refuses.
    let scratch = Scratch::new(&o.outdir, "reader-export")?;
    let main_canon = mfw_project::fs::resolve_in(p, main_rel.as_str())?;
    let main_dir = main_canon
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| format!("{main_rel} has no folder"))?;
    let conversion =
        reflow::convert::article(engine, &main_canon, &scratch.0.join("convert"), cancel, on);
    let converted = conversion.html.map_err(|e| {
        format!("{main_rel} could not be converted to HTML, so the bundle has no article: {e}")
    })?;
    let front = front_matter(&converted, &stem, &mut plan.warnings);
    let head = head(&compiled.meta, front.abstract_text.as_deref());
    let reader_flags = compiled.reader;
    let pdf_link = reader_flags.pdf_link;
    let mount_units = mounts(&widgets);
    let article = reflow::article::build(reflow::article::Input {
        html: &converted,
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
        &reflow::convert::log_errors(&conversion.log),
        &article.issues,
    ));

    plan.files.extend(article.files);
    check_sources(&out, &plan.files)?;

    // Writing starts only now: every read, hash and check above has passed.
    let stage = export::hidden_beside(&out, "partial");
    let mut total = 0u64;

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
            theme_css: &theme_css,
            author_css: &author_css,
            version,
        })
    };
    let written = (|| -> Result<(), String> {
        if single {
            let html = page(Some(&pdf_bytes), &island("mfw-widgets", &plan.pages));
            std::fs::write(&stage, html.as_bytes())
                .map_err(|e| format!("cannot write {}: {e}", stage.display()))?;
            total = html.len() as u64;
        } else {
            std::fs::create_dir_all(&stage)
                .map_err(|e| format!("cannot create {}: {e}", stage.display()))?;
            put(&stage, "paper.pdf", &pdf_bytes, &mut total)?;
            for (page, doc) in &plan.pages {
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
            let html = page(None, "");
            put(&stage, "index.html", html.as_bytes(), &mut total)?;
        }
        Ok(())
    })();
    let files = std::mem::take(&mut plan.files);
    let mut used = files.clone();
    used.push(p.root().to_path_buf());
    if version.is_some() {
        // The old script beside the new page would have that load itself again.
        outputs::clear(&out.with_file_name(VERSION))?;
    }
    match written.and_then(|()| place(&stage, &out, dest, &used)) {
        Ok(None) => {}
        Ok(Some(left)) => plan.warn(
            BundleWarningKind::LeftoverFolder,
            format!(
                "the export is done, but the folder it replaced could not be fully deleted: what is left is at {}",
                left.display()
            ),
        ),
        Err(e) => {
            // necro-allow rust/swallowed-error: best-effort cleanup after a failed export; a failure leaves the hidden staging entry beside the bundle
            let _ = clear_stage(&stage);
            return Err(e);
        }
    }
    let exported = BundleExported {
        path: out.to_string_lossy().to_string(),
        profile,
        bytes: total,
        // Report counts: saturate rather than fail a bundle already in place.
        widgets: u32::try_from(widgets.len()).unwrap_or(u32::MAX),
        warnings: plan.warnings,
    };
    Ok((exported, pdf_written, files))
}

#[cfg(test)]
mod tests;
