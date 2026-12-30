//! Document structure of a project, addressed by root-relative paths and
//! read from its index ([`crate::live`]): the file graph from a main file,
//! labels and references, citations, and what its last compile reported.
//!
//! Every result is root-relative. One read from the index carries `source`:
//! "disk" for saved files, "buffer" when an unsaved editor buffer was read.

use crate::proc::{self, CancelToken, ChildSpec, Ended, Stream};
use typed_path::{Utf8UnixPath, Utf8UnixPathBuf};

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

use crate::{Project, fs, live, outputs, tex};
use mfw_structure::graph::GraphEdge;
use mfw_structure::graph::{Document, join_rel};
use mfw_structure::{self as ms, ProjectIndex, Source};
use serde::Serialize;
use ts_rs::TS;

/// Rows per list; the rest are counted in `truncated`.
const MAX_ROWS: usize = 1000;

fn source_word(source: Source) -> String {
    match source {
        Source::Buffer => "buffer",
        Source::Disk => "disk",
    }
    .to_string()
}

fn source_of(doc: &Document, index: &ProjectIndex) -> String {
    source_word(if doc.from_buffer(index) {
        Source::Buffer
    } else {
        Source::Disk
    })
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OutlineDoc {
    pub source: String,
    #[ts(as = "String")]
    pub rel: Utf8UnixPathBuf,
    pub entries: Vec<ms::OutlineEntry>,
    pub truncated: usize,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct GraphFile {
    #[ts(as = "String")]
    pub rel: Utf8UnixPathBuf,
    pub exists: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FileGraph {
    pub source: String,
    #[ts(as = "String")]
    pub main: Utf8UnixPathBuf,
    pub files: Vec<GraphFile>,
    pub edges: Vec<GraphEdge>,
    pub truncated: usize,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LabelDef {
    pub key: String,
    #[ts(as = "String")]
    pub rel: Utf8UnixPathBuf,
    pub line: u32,
    /// Another definition of the same key exists in the document.
    pub duplicate: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct KeyUse {
    pub key: String,
    #[ts(as = "String")]
    pub rel: Utf8UnixPathBuf,
    pub line: u32,
    pub resolved: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LabelsRefs {
    pub source: String,
    #[ts(as = "String")]
    pub main: Utf8UnixPathBuf,
    pub labels: Vec<LabelDef>,
    pub refs: Vec<KeyUse>,
    pub truncated: usize,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BibFile {
    /// The resource as written (`.bib` added for `\bibliography`).
    pub target: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional, as = "Option<String>")]
    pub rel: Option<Utf8UnixPathBuf>,
    pub exists: bool,
    pub external: bool,
    pub entries: usize,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Citations {
    pub source: String,
    #[ts(as = "String")]
    pub main: Utf8UnixPathBuf,
    pub bib_files: Vec<BibFile>,
    pub cites: Vec<KeyUse>,
    pub truncated: usize,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostics {
    #[ts(as = "String")]
    pub main: Utf8UnixPathBuf,
    pub diagnostics: Vec<ms::Diagnostic>,
    pub truncated: usize,
    /// The dependency the last compile lacked, and why.
    pub missing: Option<ms::MissingDependency>,
    /// False when no compile has run yet for this main file: `diagnostics`
    /// is empty, `truncated` is 0 and `missing` is None. Run `start` then
    /// `poll` before reading diagnostics.
    pub compiled: bool,
}

/// The canonical root-relative path of an existing main file.
pub fn main_of(p: &Project, main_rel: &Utf8UnixPath) -> Result<Utf8UnixPathBuf, String> {
    let abs = fs::resolve_in(p, main_rel.as_str())?;
    if !abs.is_file() {
        return Err(format!("not a file: {}", main_rel));
    }
    fs::rel_to(&p.root, &abs)
}

/// Symbols of every reachable TeX file, in graph order.
fn doc_symbols<'a>(
    doc: &'a Document,
    index: &'a ProjectIndex,
) -> impl Iterator<Item = (&'a str, &'a ms::Symbols)> {
    doc.files.iter().filter_map(|rel| {
        index
            .get(rel)
            .and_then(|f| f.symbols)
            .map(|s| (rel.as_str(), s))
    })
}

/// Keep the first `MAX_ROWS`; return how many were dropped.
fn cap<T>(v: &mut Vec<T>) -> usize {
    let over = v.len().saturating_sub(MAX_ROWS);
    v.truncate(MAX_ROWS);
    over
}

fn outline_doc(rel: &Utf8UnixPath, text: &str, source: Source) -> OutlineDoc {
    let o = ms::outline(text);
    OutlineDoc {
        source: source_word(source),
        rel: rel.to_owned(),
        entries: o.entries,
        truncated: o.truncated,
    }
}

/// Outline of `text`, a file's text as the caller holds it.
pub fn outline_text(rel: &Utf8UnixPath, text: &str) -> OutlineDoc {
    outline_doc(rel, text, Source::Buffer)
}

/// Outline of one file of the project, as indexed.
pub fn outline_of(p: &Project, rel: &Utf8UnixPath) -> Result<OutlineDoc, String> {
    let rel = fs::rel_to(&p.root, &fs::resolve_in(p, rel.as_str())?)?;
    live::with(p, |l| {
        let (text, f) = live::indexed_text(l, &rel)?;
        Ok(outline_doc(&rel, text, f.source))
    })
}

/// Files and input edges reachable from a main file.
pub fn file_graph(p: &Project, main_rel: &Utf8UnixPath) -> Result<FileGraph, String> {
    let main = main_of(p, main_rel)?;
    Ok(live::with(p, |l| {
        let ix = &l.index;
        let doc = Document::walk(ix, main.as_str());
        let mut edges = doc.edges.clone();
        let mut files: Vec<GraphFile> = doc
            .files
            .iter()
            .map(|rel| GraphFile {
                rel: Utf8UnixPathBuf::from(rel.as_str()),
                exists: ix.get(rel).is_some(),
            })
            .collect();
        let truncated = cap(&mut files) + cap(&mut edges);
        FileGraph {
            source: source_of(&doc, ix),
            main: Utf8UnixPathBuf::from(doc.main.as_str()),
            files,
            edges,
            truncated,
        }
    }))
}

/// Label definitions and reference uses across the document.
pub fn labels_refs(p: &Project, main_rel: &Utf8UnixPath) -> Result<LabelsRefs, String> {
    let main = main_of(p, main_rel)?;
    Ok(live::with(p, |l| {
        let ix = &l.index;
        let doc = Document::walk(ix, main.as_str());
        let mut labels = Vec::new();
        let mut refs = Vec::new();
        for (rel, s) in doc_symbols(&doc, ix) {
            labels.extend(s.labels.iter().map(|k| LabelDef {
                key: k.key.clone(),
                rel: Utf8UnixPathBuf::from(rel),
                line: k.line,
                duplicate: false,
            }));
            refs.extend(s.refs.iter().map(|k| (k, rel)));
        }
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for l in &labels {
            *counts.entry(l.key.as_str()).or_default() += 1;
        }
        let dup: HashSet<String> = counts
            .into_iter()
            .filter(|&(_, n)| n > 1)
            .map(|(k, _)| k.to_string())
            .collect();
        let defined: HashSet<&str> = labels.iter().map(|l| l.key.as_str()).collect();
        let mut refs: Vec<KeyUse> = refs
            .into_iter()
            .map(|(k, rel)| KeyUse {
                resolved: defined.contains(k.key.as_str()),
                key: k.key.clone(),
                rel: Utf8UnixPathBuf::from(rel),
                line: k.line,
            })
            .collect();
        for l in &mut labels {
            l.duplicate = dup.contains(&l.key);
        }
        let truncated = cap(&mut labels) + cap(&mut refs);
        LabelsRefs {
            source: source_of(&doc, ix),
            main: Utf8UnixPathBuf::from(doc.main.as_str()),
            labels,
            refs,
            truncated,
        }
    }))
}

/// Citation uses across the document, checked against its bibliographies.
pub fn citations(p: &Project, main_rel: &Utf8UnixPath) -> Result<Citations, String> {
    let main = main_of(p, main_rel)?;
    Ok(live::with(p, |l| {
        let ix = &l.index;
        let doc = Document::walk(ix, main.as_str());
        let mut cites = Vec::new();
        let mut targets: Vec<String> = Vec::new();
        for (rel, s) in doc_symbols(&doc, ix) {
            cites.extend(s.cites.iter().map(|k| (k, rel)));
            for b in &s.bibliographies {
                if !targets.contains(&b.key) {
                    targets.push(b.key.clone());
                }
            }
        }
        let mut keys: HashSet<&str> = HashSet::new();
        let bib_files: Vec<BibFile> = targets
            .into_iter()
            .map(|target| {
                let rel = join_rel(&doc.main_dir, &target);
                let f = rel
                    .as_deref()
                    .and_then(|r| ix.get(r))
                    .filter(|f| f.text.is_some());
                let n = f.map(|f| f.bib.len()).unwrap_or(0);
                if let Some(f) = f {
                    keys.extend(f.bib.iter().map(|k| k.key.as_str()));
                }
                BibFile {
                    target,
                    external: rel.is_none(),
                    exists: f.is_some(),
                    rel: rel.map(Utf8UnixPathBuf::from),
                    entries: n,
                }
            })
            .collect();
        let mut cites: Vec<KeyUse> = cites
            .into_iter()
            .map(|(k, rel)| KeyUse {
                resolved: keys.contains(k.key.as_str()),
                key: k.key.clone(),
                rel: Utf8UnixPathBuf::from(rel),
                line: k.line,
            })
            .collect();
        let truncated = cap(&mut cites);
        Citations {
            source: source_of(&doc, ix),
            main: Utf8UnixPathBuf::from(doc.main.as_str()),
            bib_files,
            cites,
            truncated,
        }
    }))
}

/// How long `fc-list` may run before it is killed.
const FC_LIST_TIMEOUT: Duration = Duration::from_secs(10);

/// Installed font families, lowercased, from fontconfig; `None` where
/// fontconfig is absent, fails or hangs.
fn font_families() -> Option<HashSet<String>> {
    let mut spec = ChildSpec::new("fc-list", std::env::temp_dir());
    spec.args = vec![":".into(), "family".into()];
    let mut families = HashSet::new();
    let ended = proc::run(
        &spec,
        FC_LIST_TIMEOUT,
        &CancelToken::new(),
        &mut |stream, line| {
            if stream == Stream::Stdout {
                families.extend(
                    line.split(',')
                        .map(|f| f.trim().to_lowercase())
                        .filter(|f| !f.is_empty()),
                );
            }
        },
    );
    matches!(ended, Ended::Exited(s) if s.success()).then_some(families)
}

/// Dependency checks over the whole document, but for what is `missing`: every
/// package or class neither the project nor the bundle provides, biblatex
/// needing biber, shell escape, and fontspec fonts this machine lacks. A
/// package is checked once the TeX files are in `tex`, a font where fontconfig
/// lists the fonts. A file with no unsaved text over it is read as it is on
/// disk now: a watcher tells of a write only a moment later.
fn checks(
    p: &Project,
    main: &Utf8UnixPath,
    tex: &Path,
    missing: Option<&str>,
) -> Vec<ms::Diagnostic> {
    live::walk_again(p);
    live::with(p, |l| {
        let ix = &l.index;
        let doc = Document::walk(ix, main.as_str());
        let files: Vec<(String, &ms::Symbols)> = doc_symbols(&doc, ix)
            .map(|(r, s)| (r.to_string(), s))
            .collect();
        let in_project = |f: &str| {
            !f.contains('/') && join_rel(&doc.main_dir, f).is_some_and(|r| ix.get(&r).is_some())
        };
        let wants_fonts = files.iter().any(|(_, s)| !s.fonts.is_empty());
        let families = if wants_fonts { font_families() } else { None };
        let font_installed = |f: &str| {
            families
                .as_ref()
                .is_some_and(|fs| fs.contains(&f.to_lowercase()))
        };
        let env = ms::CheckEnv {
            in_bundle: &|f| !tex::lacks(tex, f),
            in_project: &in_project,
            font_installed: families
                .is_some()
                .then_some(&font_installed as &dyn Fn(&str) -> bool),
            missing,
        };
        ms::checks(&files, &env)
    })
}

/// What the last compile reported: what the document asks for that is not there,
/// then the engine's console and TeX's transcript, and what it lacked beside the
/// files in `tex`. Before any compile there is no engine log yet, so this returns
/// `compiled: false` with empty diagnostics instead of failing with a filesystem
/// error. Returns every one: `truncated` is 0.
pub fn diagnostics(
    p: &Project,
    main_rel: &Utf8UnixPath,
    tex: &Path,
) -> Result<Diagnostics, String> {
    let o = outputs::outputs_of(p, main_rel)?;
    let main = fs::rel_to(&p.root, &o.dir.join(&o.main_file))?;
    if !outputs::log_file(&o.outdir, &o.main_file).is_file() {
        return Ok(Diagnostics {
            main,
            diagnostics: Vec::new(),
            truncated: 0,
            missing: None,
            compiled: false,
        });
    }
    let log = outputs::engine_log(p, main_rel)?;
    let transcript = outputs::tex_log(p, main_rel)?;
    let (root, dir) = (p.root.to_string_lossy(), o.dir.to_string_lossy());
    let is_file = |rel: &Utf8UnixPath| p.root.join(rel.as_str()).is_file();
    let mut reported = ms::diagnostics(&log, &root, &dir, &is_file);
    // The engine prints a file as the document spells it.
    let mut own = HashMap::new();
    for rel in reported.iter_mut().filter_map(|d| d.path.as_mut()) {
        let name = own
            .entry(rel.clone())
            .or_insert_with_key(|rel| fs::own_rel(p, rel));
        rel.clone_from(name);
    }
    let missing = missing_of(&log, tex);
    let mut diagnostics = checks(p, &main, tex, missing.as_ref().map(|m| m.file.as_str()));
    diagnostics.extend(reported);
    diagnostics.extend(tex_log_warnings(p, main_rel, &transcript)?);
    Ok(Diagnostics {
        main,
        diagnostics,
        truncated: 0,
        missing,
        compiled: true,
    })
}

/// The warnings only TeX's transcript carries (undefined references and
/// citations, duplicate labels), placed through the index: the use at the
/// warned input line, else the key's first use; each definition of a
/// duplicate label.
fn tex_log_warnings(
    p: &Project,
    main_rel: &Utf8UnixPath,
    tex: &str,
) -> Result<Vec<ms::Diagnostic>, String> {
    let warnings = ms::tex_warnings(tex);
    if warnings.is_empty() {
        return Ok(Vec::new());
    }
    let lr = labels_refs(p, main_rel)?;
    let cites = citations(p, main_rel)?.cites;
    let at = |uses: &[KeyUse], key: &str, line: Option<u32>| {
        uses.iter()
            .filter(|u| u.key == key)
            .min_by_key(|u| Some(u.line) != line)
            .map(|u| (u.rel.clone(), u.line))
    };
    let mut out = Vec::new();
    for w in warnings {
        let places = match w.kind {
            ms::TexWarningKind::UndefinedReference => {
                at(&lr.refs, &w.key, w.line).into_iter().collect()
            }
            ms::TexWarningKind::UndefinedCitation => {
                at(&cites, &w.key, w.line).into_iter().collect()
            }
            ms::TexWarningKind::DuplicateLabel => lr
                .labels
                .iter()
                .filter(|l| l.key == w.key)
                .map(|l| (l.rel.clone(), l.line))
                .collect::<Vec<_>>(),
        };
        let places = if places.is_empty() {
            vec![(lr.main.clone(), w.line.unwrap_or(0))]
        } else {
            places
        };
        out.extend(places.into_iter().map(|(rel, line)| ms::Diagnostic {
            path: Some(Utf8UnixPathBuf::from(rel)),
            line,
            message: w.message.clone(),
            severity: ms::Severity::Warning,
            external: false,
        }));
    }
    Ok(out)
}

/// What the compile that wrote `log` lacked.
fn missing_of(log: &str, tex: &Path) -> Option<ms::MissingDependency> {
    let lines: Vec<&str> = log.lines().collect();
    let failed = lines.iter().any(|l| l.starts_with("error:"));
    ms::missing_dependency(&lines, !failed, &|f| !tex::lacks(tex, f))
}
