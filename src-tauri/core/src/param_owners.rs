//! Who owns each document param, from the widgets' binds and runtimes.
//!
//! `bind={<local>=<name>}` exports a widget's own param when `local` is one
//! of its runtime's `params`, and follows `name` otherwise; only the runtime
//! tells which. [`settle`] decides it for the whole document, once: the
//! exporter runs it over the runtimes it will run, and the compile's
//! diagnostics over the runtimes installed, so a mistake shows in the editor
//! before an export refuses it.
//!
//! Rules: one owner per name; a widget may take over a param the paper
//! declares (its runtime's param a number or integer whose rules hold the
//! paper's), which then has no `\paramcontrol`; every bind names a param
//! someone owns. A widget whose runtime does not run (left to its poster, or
//! not installed when compiling) may be the owner of anything it binds.

use crate::liveeq::Param;
use crate::runtimes::{OptionType, ParamSpec, RuntimeManifest};
use crate::widgets::Widget;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// How a widget's runtime stands.
pub enum Runs<'a> {
    /// It runs, with this manifest.
    Live(&'a RuntimeManifest),
    /// The export leaves it to its poster: it exports nothing.
    Poster,
    /// Its manifest cannot be read here (compiling, not installed).
    Unknown,
}

/// The settled params.
#[derive(Debug, Default)]
pub struct Owners {
    /// The manifest's `params`: every paper param and every export.
    pub params: Map<String, Value>,
    /// Each live widget's binds that resolved (its `params`), by widget id.
    pub binds: BTreeMap<String, Map<String, Value>>,
    /// Binds dropped because their owner may be a widget that does not run.
    pub warnings: Vec<String>,
}

/// Settles every widget's binds against `paper`, the document's declared
/// params; the first rule broken refuses, naming the widgets.
pub fn settle(widgets: &[(&Widget, Runs)], paper: &[Param]) -> Result<Owners, String> {
    let mut params: Map<String, Value> = paper
        .iter()
        .map(|p| (p.name.clone(), p.to_document_json()))
        .collect();
    let mut exported: BTreeMap<&str, &str> = BTreeMap::new();
    for (w, runs) in widgets {
        let Runs::Live(m) = runs else { continue };
        for b in &w.binds {
            let Some(spec) = m.params.get(&b.local) else {
                continue;
            };
            if let Some(owner) = exported.get(b.param.as_str()) {
                return Err(format!(
                    "document param `{}` is exported by both widget {owner} and widget {}; give one of them another name",
                    b.param, w.id
                ));
            }
            let entry = match paper.iter().find(|p| p.name == b.param) {
                Some(p) => take_over(w, &b.local, spec, p)?,
                None => {
                    let mut e = serde_json::to_value(spec).map_err(|e| e.to_string())?;
                    e["owner"] = w.id.clone().into();
                    e
                }
            };
            exported.insert(&b.param, &w.id);
            params.insert(b.param.clone(), entry);
        }
    }
    let maybe_owner: BTreeMap<&str, (&str, bool)> = widgets
        .iter()
        .filter(|(_, r)| !matches!(r, Runs::Live(_)))
        .flat_map(|(w, r)| {
            let poster = matches!(r, Runs::Poster);
            w.binds
                .iter()
                .map(move |b| (b.param.as_str(), (w.id.as_str(), poster)))
        })
        .collect();
    let mut out = Owners::default();
    for (w, runs) in widgets {
        if !matches!(runs, Runs::Live(_)) || w.binds.is_empty() {
            continue;
        }
        let mut kept = Map::new();
        for b in &w.binds {
            if params.contains_key(&b.param) {
                kept.insert(b.local.clone(), b.param.clone().into());
                continue;
            }
            match maybe_owner.get(b.param.as_str()) {
                Some((other, true)) => out.warnings.push(format!(
                    "widget {}: follows `{}`, which no live widget exports (widget {other} exports as a poster); it keeps its default",
                    w.id, b.param
                )),
                Some((_, false)) => {}
                None => {
                    return Err(format!(
                        "widget {}: binds `{}`, which neither the paper declares nor a widget exports",
                        w.id, b.param
                    ));
                }
            }
        }
        if !kept.is_empty() {
            out.binds.insert(w.id.clone(), kept);
        }
    }
    out.params = params;
    Ok(out)
}

/// The paper's param `p` with widget `w` as its owner, through its
/// runtime's `local`: a number or integer whose rules hold the paper's.
fn take_over(w: &Widget, local: &str, spec: &ParamSpec, p: &Param) -> Result<Value, String> {
    let fail = |why: String| {
        Err(format!(
            "widget {} cannot take over document param `{}` with its `{local}`: {why}",
            w.id, p.name
        ))
    };
    let kind = match spec.kind {
        OptionType::Number => "number",
        OptionType::Integer => "integer",
        _ => return fail("a document param is a number, and it is not".into()),
    };
    if p.control {
        return fail(
            "the text places a \\paramcontrol for it, and only its owner may set it; remove the \\paramcontrol"
                .into(),
        );
    }
    let whole = |v: f64| v.fract() == 0.0;
    if kind == "integer" && ![p.default, p.min, p.max, p.step].into_iter().all(whole) {
        return fail(
            "it takes whole numbers, and the paper's default, range or step is not".into(),
        );
    }
    if spec.minimum.is_some_and(|lo| p.min < lo) || spec.maximum.is_some_and(|hi| p.max > hi) {
        return fail(format!(
            "the paper's range [{}, {}] goes outside its own [{}, {}]",
            p.min,
            p.max,
            spec.minimum.map_or("-inf".into(), |v| v.to_string()),
            spec.maximum.map_or("inf".into(), |v| v.to_string()),
        ));
    }
    let mut e = p.to_document_json();
    e["type"] = kind.into();
    e["owner"] = w.id.clone().into();
    Ok(e)
}

/// The last compile's binds settled over the runtimes this project installs
/// (built-ins, and custom ones read without approval; one not installed may
/// own anything it binds): what the export would refuse, naming the widget
/// first in the message, or `None`. A document without widgets, or not yet
/// compiled, has nothing to check.
pub fn check_compiled(cx: &crate::Core, root_id: &str, main_rel: &str) -> Option<(String, String)> {
    let (list, _) = crate::widgets::read(cx, root_id, main_rel).ok()?;
    if list.widgets.iter().all(|w| w.binds.is_empty()) {
        return None;
    }
    let o = crate::outputs::outputs_of(cx, root_id, main_rel).ok()?;
    let text = std::fs::read_to_string(crate::widgets::sidecar_file(&o)).ok()?;
    let paper = crate::widgets::parse_sidecar(&text).ok()?.params;
    let manifests: Vec<Option<RuntimeManifest>> = list
        .widgets
        .iter()
        .map(|w| {
            let r = w.runtime.as_deref()?;
            match w.kind.builtin() {
                Some(_) => crate::builtins::by_ref(r).map(|b| b.manifest.clone()),
                None => {
                    crate::widget_approval::snapshot_runtime(cx, root_id, r)
                        .ok()?
                        .manifest
                }
            }
        })
        .collect();
    let runs: Vec<_> = list
        .widgets
        .iter()
        .zip(&manifests)
        .map(|(w, m)| match m {
            Some(m) => (w, Runs::Live(m)),
            None => (w, Runs::Unknown),
        })
        .collect();
    let why = settle(&runs, &paper).err()?;
    let id = list
        .widgets
        .iter()
        .filter_map(|w| why.find(&format!("widget {}", w.id)).map(|at| (at, &w.id)))
        .min()
        .map(|(_, id)| id.clone())
        .unwrap_or_default();
    Some((id, why))
}
