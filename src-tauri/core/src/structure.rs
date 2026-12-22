//! Document structure of a project, addressed by session root and
//! root-relative paths, read from the project index (`core::index`): the
//! file graph from a main file, labels and references, citations, and
//! pre-compile checks across it.
//!
//! Every result is root-relative and carries `source` ("disk" for saved
//! files, "buffer" when an unsaved editor buffer was read) plus a `revision`
//! over the text it read.

use crate::Core;
use crate::proc::{self, CancelToken, ChildSpec, Ended, Stream};
use typed_path::{Utf8UnixPath, Utf8UnixPathBuf};

use std::collections::{HashMap, HashSet};
use std::ops::ControlFlow;
use std::time::Duration;

use maleficium_index::ProjectIndex;
pub use maleficium_index::graph::GraphEdge;
use maleficium_index::graph::{Document, join_rel};
use maleficium_structure as ms;
use serde::Serialize;
use ts_rs::TS;

/// Rows per list; the rest are counted in `truncated`.
const MAX_ROWS: usize = 1000;

fn source_of(doc: &Document, index: &ProjectIndex) -> String {
    if doc.from_buffer(index) {
        "buffer"
    } else {
        "disk"
    }
    .to_string()
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct OutlineDoc {
    pub source: String,
    pub revision: String,
    #[schemars(with = "String")]
    pub rel: Utf8UnixPathBuf,
    pub entries: Vec<ms::OutlineEntry>,
    pub truncated: usize,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GraphFile {
    #[schemars(with = "String")]
    pub rel: Utf8UnixPathBuf,
    pub exists: bool,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FileGraph {
    pub source: String,
    pub revision: String,
    #[schemars(with = "String")]
    pub main: Utf8UnixPathBuf,
    pub files: Vec<GraphFile>,
    pub edges: Vec<GraphEdge>,
    pub truncated: usize,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct LabelDef {
    pub key: String,
    #[schemars(with = "String")]
    pub rel: Utf8UnixPathBuf,
    pub line: u32,
    /// Another definition of the same key exists in the document.
    pub duplicate: bool,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct KeyUse {
    pub key: String,
    #[schemars(with = "String")]
    pub rel: Utf8UnixPathBuf,
    pub line: u32,
    pub resolved: bool,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct LabelsRefs {
    pub source: String,
    pub revision: String,
    #[schemars(with = "String")]
    pub main: Utf8UnixPathBuf,
    pub labels: Vec<LabelDef>,
    pub refs: Vec<KeyUse>,
    pub truncated: usize,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct BibFile {
    /// The resource as written (`.bib` added for `\bibliography`).
    pub target: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub rel: Option<Utf8UnixPathBuf>,
    pub exists: bool,
    pub external: bool,
    pub entries: usize,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Citations {
    pub source: String,
    pub revision: String,
    #[schemars(with = "String")]
    pub main: Utf8UnixPathBuf,
    pub bib_files: Vec<BibFile>,
    pub cites: Vec<KeyUse>,
    pub truncated: usize,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostics {
    pub source: String,
    pub revision: String,
    #[schemars(with = "String")]
    pub main: Utf8UnixPathBuf,
    pub diagnostics: Vec<ms::Diagnostic>,
    pub truncated: usize,
    /// The dependency the last compile lacked, and why.
    pub missing: Option<ms::MissingDependency>,
    /// False when no compile has run yet for this main file: `diagnostics`
    /// is empty, `truncated` is 0, `missing` is None and `revision` is empty.
    /// Run `start` then `poll` before reading diagnostics.
    pub compiled: bool,
}

/// The canonical root-relative path of an existing main file.
pub(crate) fn main_of(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
) -> Result<Utf8UnixPathBuf, String> {
    let root = super::fs::session_root(cx, root_id)?;
    let abs = super::fs::resolve_in(cx, root_id, main_rel.as_str())?;
    if !abs.is_file() {
        return Err(format!("not a file: {}", main_rel));
    }
    super::fs::rel_to(&root, &abs)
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
pub(crate) fn cap<T>(v: &mut Vec<T>) -> usize {
    let over = v.len().saturating_sub(MAX_ROWS);
    v.truncate(MAX_ROWS);
    over
}

/// Outline of one file.
pub fn outline_of(cx: &Core, root_id: &str, rel: &Utf8UnixPath) -> Result<OutlineDoc, String> {
    let root = super::fs::session_root(cx, root_id)?;
    let abs = super::fs::resolve_in(cx, root_id, rel.as_str())?;
    let rel = super::fs::rel_to(&root, &abs)?;
    super::index::with(cx, root_id, |l| {
        let f = l
            .index
            .get(rel.as_str())
            .ok_or_else(|| format!("not a file: {}", rel))?;
        let text = f.text.ok_or_else(|| format!("no text for {}", rel))?;
        let o = ms::outline(text);
        Ok(OutlineDoc {
            source: if f.source == maleficium_index::Source::Buffer {
                "buffer"
            } else {
                "disk"
            }
            .into(),
            revision: f.revision.to_string(),
            rel: rel.clone(),
            entries: o.entries,
            truncated: o.truncated,
        })
    })?
}

/// Files and input edges reachable from a main file.
pub fn file_graph(cx: &Core, root_id: &str, main_rel: &Utf8UnixPath) -> Result<FileGraph, String> {
    let main = main_of(cx, root_id, main_rel)?;
    super::index::with(cx, root_id, |l| {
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
            revision: doc.revision(ix, &[]),
            main: Utf8UnixPathBuf::from(doc.main.as_str()),
            files,
            edges,
            truncated,
        }
    })
}

/// Every file a main file's graph reaches, root-relative and uncapped.
pub(crate) fn graph_rels(
    cx: &Core,
    root_id: &str,
    main: &Utf8UnixPath,
) -> Result<Vec<String>, String> {
    super::index::with(cx, root_id, |l| {
        Document::walk(&l.index, main.as_str()).files
    })
}

/// Label definitions and reference uses across the document.
pub fn labels_refs(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
) -> Result<LabelsRefs, String> {
    let main = main_of(cx, root_id, main_rel)?;
    super::index::with(cx, root_id, |l| {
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
            revision: doc.revision(ix, &[]),
            main: Utf8UnixPathBuf::from(doc.main.as_str()),
            labels,
            refs,
            truncated,
        }
    })
}

/// Citation uses across the document, checked against its bibliographies.
pub fn citations(cx: &Core, root_id: &str, main_rel: &Utf8UnixPath) -> Result<Citations, String> {
    let main = main_of(cx, root_id, main_rel)?;
    super::index::with(cx, root_id, |l| {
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
        let mut bib_texts: Vec<(&str, &str)> = Vec::new();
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
                    bib_texts.push((f.rel, f.text.unwrap_or("")));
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
            revision: doc.revision(ix, &bib_texts),
            main: Utf8UnixPathBuf::from(doc.main.as_str()),
            bib_files,
            cites,
            truncated,
        }
    })
}

#[derive(Debug, Clone, Serialize, schemars::JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct Precheck {
    pub source: String,
    pub revision: String,
    #[schemars(with = "String")]
    #[ts(as = "String")]
    pub main: Utf8UnixPathBuf,
    pub findings: Vec<ms::Finding>,
    /// Packages were checked against the cached bundle index (false until
    /// the first compile has cached it).
    pub bundle_checked: bool,
    /// Fonts were checked against this machine's font database.
    pub fonts_checked: bool,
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
            ControlFlow::Continue(())
        },
    );
    matches!(ended, Ended::Exited(s) if s.success()).then_some(families)
}

/// Dependency checks over the whole document before compiling: every
/// package or class neither the project nor the bundle provides, biblatex
/// needing biber, shell escape, and fontspec fonts this machine lacks.
pub fn precompile_checks(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
) -> Result<Precheck, String> {
    let main = main_of(cx, root_id, main_rel)?;
    let bundle = super::engine::bundle_files(&super::engine::cache_dir(cx.dirs()));
    super::index::with(cx, root_id, |l| {
        let ix = &l.index;
        let doc = Document::walk(ix, main.as_str());
        let files: Vec<(String, &ms::Symbols)> = doc_symbols(&doc, ix)
            .map(|(r, s)| (r.to_string(), s))
            .collect();
        let in_bundle = |f: &str| bundle.as_ref().is_some_and(|b| b.contains(f));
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
            in_bundle: bundle
                .is_some()
                .then_some(&in_bundle as &dyn Fn(&str) -> bool),
            in_project: &in_project,
            font_installed: families
                .is_some()
                .then_some(&font_installed as &dyn Fn(&str) -> bool),
        };
        let findings = ms::precompile_checks(&files, &env);
        Precheck {
            source: source_of(&doc, ix),
            revision: doc.revision(ix, &[]),
            main: Utf8UnixPathBuf::from(doc.main.as_str()),
            findings,
            bundle_checked: bundle.is_some(),
            fonts_checked: !wants_fonts || families.is_some(),
        }
    })
}

/// Structured diagnostics from the last compile: its last engine run's
/// console (an earlier run it retried is not the document's problem) and
/// TeX's transcript. Before any compile there is no engine log yet, so this
/// returns `compiled: false` with empty diagnostics instead of failing with
/// a filesystem error: run `start` then `poll` before reading diagnostics.
/// The compiled paper's widgets are checked when `paper` is given (it is
/// `None` when the paper does not read). A paper whose package is older than
/// the app gets one error, on the main file's first line.
pub fn diagnostics(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    max: usize,
    paper: Option<&crate::widgets::Paper>,
) -> Result<Diagnostics, String> {
    let root = super::fs::session_root(cx, root_id)?;
    let o = super::outputs_of(cx, root_id, main_rel)?;
    let main = super::fs::rel_to(&root, &o.dir.join(&o.main_file))?;
    if !super::log_file(&o.outdir, &o.main_file).is_file() {
        return Ok(Diagnostics {
            source: "disk".into(),
            revision: String::new(),
            main,
            diagnostics: Vec::new(),
            truncated: 0,
            missing: None,
            compiled: false,
        });
    }
    let log = super::engine_log(cx, root_id, main_rel)?;
    let last = super::engine::last_attempt(&log);
    let tex = super::tex_log(cx, root_id, main_rel)?;
    let mut diagnostics = ms::diagnostics(last, &root.to_string_lossy(), &o.dir.to_string_lossy());
    diagnostics.extend(tex_log_warnings(cx, root_id, main_rel, &tex)?);
    if crate::widgets::from_old_package(&o) {
        diagnostics.push(ms::Diagnostic {
            path: Some(main.clone()),
            line: 1,
            message: crate::widgets::OLD_PACKAGE.to_string(),
            severity: ms::Severity::Error,
            external: false,
        });
    }
    let refusals = paper
        .map(|p| crate::papers::diagnostics(cx, root_id, main_rel, p))
        .unwrap_or_default();
    diagnostics.extend(placed(cx, root_id, main_rel, paper, refusals)?);
    let over = diagnostics.len().saturating_sub(max);
    diagnostics.truncate(max);
    Ok(Diagnostics {
        source: "disk".into(),
        revision: ms::revision([("log", log.as_str()), ("tex", tex.as_str())]),
        main,
        diagnostics,
        truncated: over,
        missing: missing_of(cx, last),
        compiled: true,
    })
}

/// Widget diagnostics as diagnostics of their widgets' source: the line
/// where the widget's macro ends, in the file the paper's widget list
/// records. A widget the list lacks goes on the main file's first line.
pub(crate) fn placed(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    paper: Option<&crate::widgets::Paper>,
    of_widgets: Vec<crate::papers::WidgetDiagnostic>,
) -> Result<Vec<ms::Diagnostic>, String> {
    if of_widgets.is_empty() {
        return Ok(Vec::new());
    }
    let root = super::fs::session_root(cx, root_id)?;
    let o = super::outputs_of(cx, root_id, main_rel)?;
    let main = super::fs::rel_to(&root, &o.dir.join(&o.main_file))?;
    let at = |id: &str| {
        let at = paper?.widgets.iter().find(|w| w.id == id)?.at.as_ref()?;
        let path = match &at.file {
            None => main.clone(),
            Some(f) => super::fs::rel_to(&root, &o.dir.join(f.as_str())).ok()?,
        };
        Some((path, at.line))
    };
    Ok(of_widgets
        .into_iter()
        .map(|w| {
            let (path, line) = at(&w.widget).unwrap_or_else(|| (main.clone(), 1));
            ms::Diagnostic {
                path: Some(path),
                line,
                message: w.message,
                severity: w.severity,
                external: false,
            }
        })
        .collect())
}

/// The warnings only TeX's transcript carries (undefined references and
/// citations, duplicate labels), placed through the index: the use at the
/// warned input line, else the key's first use; each definition of a
/// duplicate label.
fn tex_log_warnings(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    tex: &str,
) -> Result<Vec<ms::Diagnostic>, String> {
    let warnings = ms::tex_warnings(tex);
    if warnings.is_empty() {
        return Ok(Vec::new());
    }
    let lr = labels_refs(cx, root_id, main_rel)?;
    let cites = citations(cx, root_id, main_rel)?.cites;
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

/// What the compile that wrote `log` lacked: read from its console lines,
/// else from the cache (an empty log with nothing cached means the compile
/// stopped before spawning; a drifted digest distrusts a clean run).
fn missing_of(cx: &Core, log: &str) -> Option<ms::MissingDependency> {
    use super::engine::{self, DigestCheck};
    let cache = engine::cache_dir(cx.dirs());
    let lines: Vec<&str> = log.lines().collect();
    let failed = lines.iter().any(|l| l.starts_with("error:"));
    let in_bundle = |f: &str| engine::bundle_files(&cache).is_none_or(|n| n.contains(f));
    let reason = match engine::check_digest(&cache) {
        DigestCheck::Unresolved if lines.is_empty() => Some(ms::MissingReason::CacheEmpty),
        DigestCheck::Changed(_) => Some(ms::MissingReason::BundleChanged),
        _ => None,
    };
    ms::missing_dependency(&lines, !failed, &in_bundle)
        .map(ms::offline_reading)
        .or(reason.map(|reason| ms::MissingDependency { file: None, reason }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn project(cx: &Core, name: &str, files: &[(&str, &str)]) -> (String, PathBuf) {
        let dir = crate::test_scratch::dir(&format!("st-{}", name));
        let _ = std::fs::remove_dir_all(&dir);
        for (rel, text) in files {
            let p = dir.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        let canon = dunce::canonicalize(&dir).unwrap();
        let id = format!("st-{}", name);
        super::super::grant_root(cx, &id, &canon.to_string_lossy()).unwrap();
        (id, canon)
    }

    fn path(rel: &str) -> &Utf8UnixPath {
        Utf8UnixPath::new(rel)
    }

    fn paper_main() -> &'static Utf8UnixPath {
        path("paper/main.tex")
    }

    /// The diagnostics of `paper/main.tex` after a compile that left
    /// `logs` (the engine's, then TeX's), or before any compile.
    fn diagnosed(cx: &Core, id: &str, logs: &[&str], max: usize) -> Diagnostics {
        let o = super::super::outputs_of(cx, id, paper_main()).unwrap();
        let _ = std::fs::remove_dir_all(&o.outdir);
        if !logs.is_empty() {
            std::fs::create_dir_all(&o.outdir).unwrap();
        }
        let files = [super::super::log_file, super::super::tex_log_file];
        for (log, file) in logs.iter().zip(files) {
            std::fs::write(file(&o.outdir, &o.main_file), log).unwrap();
        }
        let d = diagnostics(cx, id, paper_main(), max, None).unwrap();
        let _ = std::fs::remove_dir_all(&o.outdir);
        d
    }

    const MAIN: &str = "\\documentclass{article}\n\\begin{document}\n\\section{Intro}\\label{sec:intro}\n\\input{chapters/a}\n\\include{chapters/b}\n\\input{../escape}\n\\input{missing}\nSee \\ref{sec:a} \\ref{nope} \\cite{knuth, ghost}\n\\bibliography{refs}\n\\end{document}\n";

    fn sample(cx: &Core, name: &str) -> (String, PathBuf) {
        project(
            cx,
            name,
            &[
                ("paper/main.tex", MAIN),
                (
                    "paper/chapters/a.tex",
                    "\\section{A}\\label{sec:a}\\label{sec:intro}\n\\input{chapters/a}\n",
                ),
                ("paper/chapters/b.tex", "\\cite{lamport}\n"),
                ("paper/refs.bib", "@book{knuth,\n}\n@book{lamport,\n}\n"),
            ],
        )
    }

    #[test]
    fn graph_walks_inputs_from_the_main_dir() {
        let cx = &Core::default();
        let (id, _) = sample(cx, "graph");
        let g = file_graph(cx, &id, paper_main()).unwrap();
        assert_eq!(g.source, "disk");
        assert_eq!(g.main, "paper/main.tex");
        let files: Vec<(&str, bool)> = g.files.iter().map(|f| (f.rel.as_str(), f.exists)).collect();
        assert_eq!(
            files,
            vec![
                ("paper/main.tex", true),
                ("paper/chapters/a.tex", true),
                ("paper/chapters/b.tex", true),
                ("escape.tex", false),
                ("paper/missing.tex", false),
            ]
        );
        // The self-input is an edge but not a second visit.
        assert_eq!(
            g.edges
                .iter()
                .filter(|e| e.from == "paper/chapters/a.tex")
                .count(),
            1
        );
        let json = serde_json::to_string(&g).unwrap();
        assert!(
            !json.contains(&std::env::temp_dir().to_string_lossy().to_string()),
            "{json}"
        );
    }

    #[test]
    fn labels_refs_resolve_across_files() {
        let cx = &Core::default();
        let (id, _) = sample(cx, "labels");
        let lr = labels_refs(cx, &id, paper_main()).unwrap();
        let dup: Vec<(&str, &str, bool)> = lr
            .labels
            .iter()
            .map(|l| (l.key.as_str(), l.rel.as_str(), l.duplicate))
            .collect();
        assert_eq!(
            dup,
            vec![
                ("sec:intro", "paper/main.tex", true),
                ("sec:a", "paper/chapters/a.tex", false),
                ("sec:intro", "paper/chapters/a.tex", true),
            ]
        );
        let refs: Vec<(&str, bool)> = lr
            .refs
            .iter()
            .map(|r| (r.key.as_str(), r.resolved))
            .collect();
        assert_eq!(refs, vec![("sec:a", true), ("nope", false)]);
    }

    #[test]
    fn citations_check_the_bibliography() {
        let cx = &Core::default();
        let (id, _) = sample(cx, "cites");
        let c = citations(cx, &id, paper_main()).unwrap();
        assert_eq!(c.bib_files.len(), 1);
        assert_eq!(c.bib_files[0].rel.as_deref(), Some(path("paper/refs.bib")));
        assert_eq!(c.bib_files[0].entries, 2);
        let cites: Vec<(&str, &str, bool)> = c
            .cites
            .iter()
            .map(|k| (k.key.as_str(), k.rel.as_str(), k.resolved))
            .collect();
        assert_eq!(
            cites,
            vec![
                ("knuth", "paper/main.tex", true),
                ("ghost", "paper/main.tex", false),
                ("lamport", "paper/chapters/b.tex", true),
            ]
        );
    }

    #[test]
    fn revision_tracks_content() {
        let cx = &Core::default();
        let (id, root) = sample(cx, "rev");
        let a = labels_refs(cx, &id, paper_main()).unwrap().revision;
        assert_eq!(a, labels_refs(cx, &id, paper_main()).unwrap().revision);
        std::fs::write(root.join("paper/chapters/b.tex"), "changed\n").unwrap();
        assert_ne!(a, labels_refs(cx, &id, paper_main()).unwrap().revision);
    }

    #[test]
    fn buffers_laid_over_the_index_are_read_and_named() {
        let cx = &Core::default();
        let (id, _) = sample(cx, "overlay");
        assert_eq!(labels_refs(cx, &id, paper_main()).unwrap().source, "disk");
        super::super::index::overlay(
            cx,
            &id,
            path("paper/chapters/b.tex"),
            Some("\\label{fresh}".into()),
        )
        .unwrap();
        let lr = labels_refs(cx, &id, paper_main()).unwrap();
        assert_eq!(lr.source, "buffer");
        assert!(lr.labels.iter().any(|l| l.key == "fresh"));
    }

    #[test]
    fn outline_and_escapes() {
        let cx = &Core::default();
        let (id, _) = sample(cx, "outline");
        let o = outline_of(cx, &id, path("paper/chapters/a.tex")).unwrap();
        assert_eq!(o.rel, "paper/chapters/a.tex");
        assert_eq!(o.entries[0].title, "A");
        assert!(outline_of(cx, &id, path("../x.tex")).is_err());
        assert!(file_graph(cx, &id, path("paper")).is_err());
        assert!(file_graph(cx, "nope", paper_main()).is_err());
    }

    #[test]
    fn diagnostics_place_tex_log_warnings_on_their_uses() {
        let cx = &Core::default();
        let (id, _) = sample(cx, "texwarn");
        let tex = "LaTeX Warning: Reference `nope' on page 1 undefined on input line 8.\n\
             LaTeX Warning: Citation `ghost' on page 1 undefined on input line 8.\n\
             LaTeX Warning: Label `sec:intro' multiply defined.\n";
        let d = diagnosed(cx, &id, &["note: done", tex], 100);
        let got: Vec<(Option<&str>, u32, ms::Severity)> = d
            .diagnostics
            .iter()
            .map(|x| {
                (
                    x.path.as_deref().map(Utf8UnixPath::as_str),
                    x.line,
                    x.severity,
                )
            })
            .collect();
        let w = ms::Severity::Warning;
        assert_eq!(
            got,
            vec![
                (Some("paper/main.tex"), 8, w),
                (Some("paper/main.tex"), 8, w),
                (Some("paper/main.tex"), 3, w),
                (Some("paper/chapters/a.tex"), 1, w),
            ]
        );
        assert!(d.diagnostics[0].message.contains("`nope'"));
    }

    #[test]
    fn diagnostics_skip_a_run_the_compile_retried() {
        let cx = &Core::default();
        let (id, _) = sample(cx, "retried");
        let log = "note: using only cached resource files\n\
             error: main.tex:1: ! LaTeX Error: File `beamer.cls' not found.\n\
             trying online: fetching beamer.cls\n\
             note: Running TeX ...\n\
             note: Writing `main.pdf`";
        let d = diagnosed(cx, &id, &[log], 100);
        assert!(d.diagnostics.is_empty(), "{:?}", d.diagnostics);
        assert_eq!(d.missing, None);
    }

    #[test]
    fn diagnostics_rebase_the_engine_log() {
        let cx = &Core::default();
        let (id, root) = sample(cx, "diag");
        let log = format!(
            "error: main.tex:3: Undefined control sequence\n{}/paper/chapters/a.tex:1: x\n/usr/share/x.tex:2: y\n",
            root.to_string_lossy()
        );
        let d = diagnosed(cx, &id, &[&log], 2);
        let got: Vec<(Option<&str>, u32, bool)> = d
            .diagnostics
            .iter()
            .map(|x| {
                (
                    x.path.as_deref().map(Utf8UnixPath::as_str),
                    x.line,
                    x.external,
                )
            })
            .collect();
        assert_eq!(
            got,
            vec![
                (Some("paper/main.tex"), 3, false),
                (Some("paper/chapters/a.tex"), 1, false)
            ]
        );
        assert_eq!(d.truncated, 1);
        assert!(d.compiled);
    }

    #[test]
    fn diagnostics_say_once_that_a_paper_has_an_old_package() {
        let cx = &Core::default();
        let (id, _) = sample(cx, "oldpackage");
        let o = super::super::outputs_of(cx, &id, paper_main()).unwrap();
        std::fs::create_dir_all(&o.outdir).unwrap();
        std::fs::write(
            super::super::log_file(&o.outdir, &o.main_file),
            "note: done",
        )
        .unwrap();
        std::fs::write(
            crate::widgets::sidecar_file(&o),
            "mfw 1\nwidget|a|custom|html:w/a\nwidget|b|custom|html:w/b\n",
        )
        .unwrap();
        let d = diagnostics(cx, &id, paper_main(), 100, None).unwrap();
        let _ = std::fs::remove_dir_all(&o.outdir);
        assert_eq!(
            d.diagnostics,
            [ms::Diagnostic {
                path: Some("paper/main.tex".into()),
                line: 1,
                message: crate::widgets::OLD_PACKAGE.into(),
                severity: ms::Severity::Error,
                external: false,
            }]
        );
    }

    #[test]
    fn diagnostics_before_any_compile_reports_not_compiled() {
        let cx = &Core::default();
        let (id, _) = sample(cx, "never");
        let d = diagnosed(cx, &id, &[], 100);
        assert!(!d.compiled);
        assert!(d.diagnostics.is_empty());
        assert_eq!(d.truncated, 0);
        assert_eq!(d.missing, None);
        assert_eq!(d.main, "paper/main.tex");
        assert_eq!(d.source, "disk");
        assert!(d.revision.is_empty());
    }
}
