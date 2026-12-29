//! Document structure of a paper from its conversion, not its PDF: the
//! sections, theorems, equations, citations, figures and widgets of one
//! main file's converted HTML.
//!
//! The converter ([`mfw_papers::reflow::convert`]) turns the main file into one
//! HTML document; [`parse`] reads the six categories out of that HTML, and
//! [`document_structure`] runs the two ends (convert, then parse) against a
//! session root. Nothing here parses the PDF. What this reports for widgets
//! is the conversion's own placeholders in document order (each entry's
//! `index`), so the call works before any compile; the last compile's
//! sidecar gives their ids and folders.
//!
//! Two honest limits of reading the conversion. Citation keys are latexml's
//! bibliography ids (`bib.bib1`), not the `\cite` keys as written: the
//! source-level keys live with the `citations` tool. Figures that hold a
//! widget placeholder are listed under both figures (their caption) and
//! widgets.

use crate::{Actor, Service};
use typed_path::{Utf8UnixPath, Utf8UnixPathBuf};

use mfw_papers::reflow::{convert, join};
use mfw_project::RootId;
use mfw_project::structure::{cap, main_of};
use serde::Serialize;
use ts_rs::TS;

/// Longest statement or bibliography entry kept, in chars.
const MAX_TEXT_CHARS: usize = 500;

/// One converted heading: its latexml id, its typeset title and its depth
/// (1 for a top-level section). The bibliography section is not one.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Section {
    pub id: String,
    pub title: String,
    pub level: u32,
}

/// One `ltx_theorem` block: its latexml id (empty when unlabeled), the
/// environment kind (`theorem`, `lemma`, …), its heading when it has one
/// and its text, capped at [`MAX_TEXT_CHARS`] chars.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Theorem {
    pub id: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub title: Option<String>,
    pub statement: String,
}

/// One `ltx_Math` element: its latexml id, the TeX latexml read
/// (`alttext`), whether it sat inline or as a block, and the equation
/// number beside it when the conversion typeset one.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Equation {
    pub id: String,
    pub tex: String,
    pub display: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub number: Option<String>,
}

/// One bibliography entry by its converted id: how many `ltx_cite` links
/// point at it and its entry text, capped at [`MAX_TEXT_CHARS`] chars.
/// Cited ids with no entry keep `entry` absent.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Citation {
    pub key: String,
    pub cites: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub entry: Option<String>,
}

/// One `ltx_figure`: its latexml id, its caption text and the graphic the
/// converter recorded for it (`data-graphic`), absent for widget floats
/// and uncaptioned images.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Figure {
    pub id: String,
    pub caption: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub graphic: Option<String>,
}

/// One widget placeholder of the conversion, in document order.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WidgetRef {
    pub index: u32,
    /// Its `id=` as the last compile recorded it: absent before a compile
    /// and when the paper's widgets have changed since.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub id: Option<String>,
    /// Its folder, from the project root: absent when `id` is.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub folder: Option<String>,
}

/// The six categories of one paper, in document order within each.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DocumentStructure {
    #[ts(as = "String")]
    pub main: Utf8UnixPathBuf,
    pub sections: Vec<Section>,
    pub theorems: Vec<Theorem>,
    pub equations: Vec<Equation>,
    pub citations: Vec<Citation>,
    pub figures: Vec<Figure>,
    pub widgets: Vec<WidgetRef>,
    pub truncated: usize,
}

/// The categories read from the page itself: all but the widgets.
#[derive(Debug, Default)]
pub struct Parts {
    pub sections: Vec<Section>,
    pub theorems: Vec<Theorem>,
    pub equations: Vec<Equation>,
    pub citations: Vec<Citation>,
    pub figures: Vec<Figure>,
}

/// Whitespace-normalized text.
fn words(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whitespace-normalized text, capped at `max` chars.
fn capped(s: &str, max: usize) -> String {
    let s = words(s);
    match s.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", &s[..end]),
        None => s,
    }
}

fn class_of(n: &dom_query::NodeRef) -> String {
    n.attr("class").map(|c| c.to_string()).unwrap_or_default()
}

fn has_class(n: &dom_query::NodeRef, class: &str) -> bool {
    class_of(n).split_whitespace().any(|c| c == class)
}

fn id_of(n: &dom_query::NodeRef) -> String {
    n.id_attr().map(|i| i.to_string()).unwrap_or_default()
}

/// The first heading child (`h1`..`h6`) of a section or theorem block.
fn heading<'a>(n: &dom_query::NodeRef<'a>) -> Option<dom_query::NodeRef<'a>> {
    n.element_children().into_iter().find(|c| {
        ["h1", "h2", "h3", "h4", "h5", "h6"]
            .iter()
            .any(|h| c.has_name(h))
    })
}

/// The equation number beside a `ltx_Math` element: the text of the
/// `ltx_eqn_eqno` cell of its row, if it has one.
fn equation_number(m: &dom_query::NodeRef) -> Option<String> {
    let row = m
        .ancestors(None)
        .into_iter()
        .find(|a| a.has_name("tr") && has_class(a, "ltx_equation"))?;
    for cell in row.element_children() {
        if (cell.has_name("td") || cell.has_name("th")) && has_class(&cell, "ltx_eqn_eqno") {
            let t = words(cell.text().as_ref());
            if !t.is_empty() {
                return Some(t);
            }
        }
    }
    None
}

/// The placeholders as widget refs; refused past `u32::MAX` widgets.
fn widget_refs(found: Vec<join::Placeholder>) -> Result<Vec<WidgetRef>, String> {
    found
        .into_iter()
        .map(|h| {
            let index = u32::try_from(h.index)
                .map_err(|_| format!("widget {} is past the countable range", h.index))?;
            Ok(WidgetRef {
                index,
                id: None,
                folder: None,
            })
        })
        .collect()
}

/// The categories of converted HTML but its widgets, in document order within each.
pub fn parse(html: &str) -> Parts {
    let doc = dom_query::Document::from(html);
    let mut out = Parts::default();

    for s in doc.select("section").nodes() {
        if has_class(s, "ltx_bibliography") {
            continue;
        }
        let id = id_of(s);
        if id.is_empty() {
            continue;
        }
        let depth = s
            .ancestors(None)
            .into_iter()
            .filter(|a| a.has_name("section"))
            .count();
        // A display level: saturates.
        let level = u32::try_from(depth).unwrap_or(u32::MAX).saturating_add(1);
        let title = heading(s)
            .map(|h| words(h.text().as_ref()))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "(untitled)".to_string());
        out.sections.push(Section { id, title, level });
    }

    for t in doc.select("div.ltx_theorem").nodes() {
        let kind = class_of(t)
            .split_whitespace()
            .find_map(|c| c.strip_prefix("ltx_theorem_"))
            .unwrap_or("theorem")
            .to_string();
        let title = heading(t)
            .map(|h| words(h.text().as_ref()))
            .filter(|t| !t.is_empty());
        out.theorems.push(Theorem {
            id: id_of(t),
            kind,
            title,
            statement: capped(t.text().as_ref(), MAX_TEXT_CHARS),
        });
    }

    for m in doc.select("math.ltx_Math").nodes() {
        let id = id_of(m);
        if id.is_empty() {
            continue;
        }
        out.equations.push(Equation {
            id,
            tex: m.attr("alttext").map(|v| v.to_string()).unwrap_or_default(),
            display: m
                .attr("display")
                .map(|v| v.to_string())
                .unwrap_or_else(|| "inline".to_string()),
            number: equation_number(m),
        });
    }

    let mut uses: Vec<String> = Vec::new();
    for a in doc.select("cite.ltx_cite a[href]").nodes() {
        let href = a.attr("href").map(|h| h.to_string()).unwrap_or_default();
        if let Some((_, frag)) = href.split_once('#') {
            let frag = frag.trim();
            if !frag.is_empty() {
                uses.push(frag.to_string());
            }
        }
    }
    let mut entries: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for li in doc.select("li.ltx_bibitem").nodes() {
        let id = id_of(li);
        if id.is_empty() {
            continue;
        }
        entries
            .entry(id)
            .or_insert_with(|| capped(li.text().as_ref(), MAX_TEXT_CHARS));
    }
    let mut keys: Vec<String> = uses.to_vec();
    for id in entries.keys() {
        if !keys.contains(id) {
            keys.push(id.clone());
        }
    }
    keys.sort();
    keys.dedup();
    for key in keys {
        out.citations.push(Citation {
            // A display count: saturates.
            cites: u32::try_from(uses.iter().filter(|u| *u == &key).count()).unwrap_or(u32::MAX),
            entry: entries.get(&key).cloned(),
            key,
        });
    }

    let mut captions: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for cap in doc.select("figure.ltx_figure figcaption").nodes() {
        let Some(fig) = cap
            .ancestors(None)
            .into_iter()
            .find(|a| a.has_name("figure"))
        else {
            continue;
        };
        let id = id_of(&fig);
        if id.is_empty() {
            continue;
        }
        captions
            .entry(id)
            .or_insert_with(|| words(cap.text().as_ref()));
    }
    let mut graphics: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for img in doc.select("figure.ltx_figure img.ltx_graphics").nodes() {
        let Some(fig) = img
            .ancestors(None)
            .into_iter()
            .find(|a| a.has_name("figure"))
        else {
            continue;
        };
        let id = id_of(&fig);
        if id.is_empty() {
            continue;
        }
        let g = img
            .attr("data-graphic")
            .map(|v| v.to_string())
            .unwrap_or_default();
        if g.is_empty() {
            continue;
        }
        graphics.entry(id).or_insert(g);
    }
    for fig in doc.select("figure.ltx_figure").nodes() {
        let id = id_of(fig);
        if id.is_empty() {
            continue;
        }
        out.figures.push(Figure {
            caption: captions.remove(&id).unwrap_or_default(),
            graphic: graphics.remove(&id),
            id,
        });
    }

    out
}

/// The six categories of a main file's conversion. Converts the main file
/// from its saved files, then parses the result; a conversion that produced no
/// HTML is an error, never an empty document. Needs no compile: widgets are the
/// conversion's placeholders, named by the last compile's sidecar when it
/// records the same ones.
pub fn document_structure(
    cx: &Service,
    root_id: RootId,
    main_rel: &Utf8UnixPath,
    actor: Actor,
) -> Result<DocumentStructure, String> {
    let project = &cx.project(root_id)?;
    let rel = main_of(project, main_rel)?.into_string();
    let abs = mfw_project::fs::resolve_in(project, main_rel.as_str())?;
    let scratch = mfw_papers::bundle::Scratch::new(&std::env::temp_dir(), "maleficium-document")?;
    let mut log = crate::log::install(cx, actor, root_id, cx.exit_token());
    let conversion = convert::article(
        cx.engine(),
        &abs,
        &scratch.path().join("convert"),
        cx.exit_token(),
        &mut |install| log(&install),
    );
    let html = conversion
        .html
        .map_err(|e| format!("{main_rel} could not be converted to HTML: {e}"))?;
    let placeholders = join::extract_placeholders(&html).map_err(|e| e.to_string())?;
    let mut widgets = widget_refs(placeholders)?;
    let mut p = parse(&html);
    let recorded = mfw_papers::widgets::read(project, main_rel)
        .map(|p| p.widgets)
        .unwrap_or_default();
    if join::join(&html, &recorded).is_ok() {
        for (w, r) in widgets.iter_mut().zip(recorded) {
            (w.id, w.folder) = (Some(r.id), Some(r.folder));
        }
    }
    let truncated = cap(&mut p.sections)
        + cap(&mut p.theorems)
        + cap(&mut p.equations)
        + cap(&mut p.citations)
        + cap(&mut p.figures)
        + cap(&mut widgets);
    Ok(DocumentStructure {
        main: Utf8UnixPathBuf::from(rel),
        sections: p.sections,
        theorems: p.theorems,
        equations: p.equations,
        citations: p.citations,
        figures: p.figures,
        widgets,
        truncated,
    })
}
