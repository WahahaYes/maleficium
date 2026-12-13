//! Live equations: the sidecar records `liveequation` writes.
//!
//! The package (`maleficium-interactive.sty`) typesets each equation at its
//! params' defaults and writes sidecar lines after it; its "live equations:
//! the macros" header holds their format. Their `shown` field is the text the
//! PDF typeset, which the exporter puts in the article's MathML (the
//! converter cannot evaluate a formula).
//!
//! A result's formula is carried as written: the package (`l3fp`) and the
//! reader (`embed-runtime/src/expr.ts`, which holds the grammar) check it.

#[cfg(test)]
mod tests;

/// How the reader runs an equation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The reader updates the article's equation in place.
    Inline,
    /// The equation runs as the `liveeq@1` widget.
    Widget,
}

/// A live equation as the sidecar records it.
#[derive(Debug, Clone, PartialEq)]
pub struct Equation {
    pub id: String,
    pub label: Option<String>,
    /// The typeset number; None for `liveequation*`.
    pub number: Option<String>,
    pub mode: Mode,
    pub alt: Option<String>,
    pub params: Vec<Param>,
    pub results: Vec<LiveResult>,
}

/// One param: its numbers as the author wrote them, parsed.
#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    /// A document param (`docparam`), or one an equation uses (`docref`).
    pub document: bool,
    pub name: String,
    pub default: f64,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    /// Decimals shown.
    pub places: u32,
    /// The default as the PDF shows it.
    pub shown: String,
    /// A document param the text places a `\paramcontrol` for.
    pub control: bool,
}

/// One `\liveresult`, numbered from 1 in its equation.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveResult {
    pub n: u32,
    pub places: u32,
    pub shown: String,
    pub formula: String,
}

impl Equation {
    /// The bundle manifest's `equations` entry (schema `$defs/equation`).
    pub fn to_json(&self) -> serde_json::Value {
        let mut e = serde_json::Map::new();
        e.insert("id".into(), self.id.clone().into());
        for (k, v) in [
            ("label", &self.label),
            ("number", &self.number),
            ("alt", &self.alt),
        ] {
            if let Some(v) = v {
                e.insert(k.into(), v.clone().into());
            }
        }
        let mode = match self.mode {
            Mode::Inline => "inline",
            Mode::Widget => "widget",
        };
        e.insert("mode".into(), mode.into());
        e.insert(
            "params".into(),
            self.params
                .iter()
                .map(|p| {
                    let mut j = serde_json::json!({
                        "name": p.name, "default": p.default, "min": p.min, "max": p.max,
                        "step": p.step, "places": p.places,
                    });
                    if p.document {
                        j["document"] = true.into();
                    }
                    j
                })
                .collect(),
        );
        e.insert(
            "results".into(),
            self.results
                .iter()
                .map(|r| serde_json::json!({ "n": r.n, "places": r.places, "formula": r.formula }))
                .collect(),
        );
        e.into()
    }
}

/// Most decimals a param or result may show.
pub const MAX_PLACES: u32 = 99;

impl Param {
    /// The bundle manifest's `params` entry for a document param (schema
    /// `$defs/param`), owned by the paper.
    pub fn to_document_json(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "number", "default": self.default, "owner": "paper",
            "minimum": self.min, "maximum": self.max, "step": self.step, "places": self.places,
        })
    }
}

/// An equation param name: letters, then letters or digits; not `pi`.
pub fn valid_param_name(name: &str) -> bool {
    let mut b = name.bytes();
    b.next().is_some_and(|c| c.is_ascii_alphabetic())
        && b.all(|c| c.is_ascii_alphanumeric())
        && name != "pi"
}

/// A document param name: a lowercase letter then up to 23 lowercase
/// letters or digits (schema `params` property names).
pub fn valid_document_name(name: &str) -> bool {
    let b = name.as_bytes();
    (1..=24).contains(&b.len())
        && b[0].is_ascii_lowercase()
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

/// Whether a sidecar record kind is a live equation's or a document
/// param's.
pub(crate) fn is_record(kind: &str) -> bool {
    matches!(
        kind,
        "liveeq" | "param" | "result" | "docparam" | "docref" | "paramcontrol"
    )
}

/// `name|default|min|max|step|places|shown` parsed and checked.
fn parse_param(f: &[&str], document: bool) -> Result<Param, String> {
    let name = f[0];
    let num = |s: &str, what: &str| {
        plain_decimal(s).ok_or_else(|| format!("param {name}: {what} `{s}` is not a plain decimal"))
    };
    let p = Param {
        document,
        name: name.to_string(),
        default: num(f[1], "default")?,
        min: num(f[2], "min")?,
        max: num(f[3], "max")?,
        step: num(f[4], "step")?,
        places: places(f[5])?,
        shown: shown(f[6])?,
        control: false,
    };
    if !(p.min < p.max && p.step > 0.0 && p.min <= p.default && p.default <= p.max) {
        return Err(format!(
            "param {name}: needs min < max, step > 0 and the default in [min, max]"
        ));
    }
    Ok(p)
}

/// Adds sidecar line `n` (a `liveeq`, `param`, `result`, `docparam` or
/// `docref` record) to `out` or `docs`. Params, uses and results follow their
/// equation's line; a document param is declared before any use.
pub(crate) fn add_record(
    out: &mut Vec<Equation>,
    docs: &mut Vec<Param>,
    n: usize,
    line: &str,
) -> Result<(), String> {
    let at = |e: String| format!("widget sidecar line {n}: {e}");
    let kind = line.split('|').next().unwrap_or("");
    match kind {
        "liveeq" => {
            let f: Vec<&str> = line.split('|').collect();
            if f.len() != 6 {
                return Err(at(format!(
                    "{} fields in a liveeq record, expected 6",
                    f.len()
                )));
            }
            let id = f[1];
            if !crate::widgets::valid_id(id) {
                return Err(at(format!("invalid equation id `{id}`")));
            }
            if out.iter().any(|e| e.id == id) {
                return Err(at(format!("duplicate equation id `{id}`")));
            }
            let mode = match f[4] {
                "inline" => Mode::Inline,
                "widget" => Mode::Widget,
                m => {
                    return Err(at(format!(
                        "equation {id}: mode `{m}` is not inline or widget"
                    )));
                }
            };
            out.push(Equation {
                id: id.to_string(),
                label: opt(f[2]),
                number: opt(f[3]),
                mode,
                alt: opt(f[5]),
                params: Vec::new(),
                results: Vec::new(),
            });
            Ok(())
        }
        "param" => {
            let f: Vec<&str> = line.split('|').collect();
            if f.len() != 9 {
                return Err(at(format!(
                    "{} fields in a param record, expected 9",
                    f.len()
                )));
            }
            let eq = last(out, f[1]).map_err(at)?;
            let name = f[2];
            if !valid_param_name(name) {
                return Err(at(format!(
                    "equation {}: invalid param name `{name}`",
                    eq.id
                )));
            }
            if eq.params.iter().any(|p| p.name == name) {
                return Err(at(format!("equation {}: param `{name}` twice", eq.id)));
            }
            let p = parse_param(&f[2..], false).map_err(at)?;
            eq.params.push(p);
            Ok(())
        }
        "docparam" => {
            let f: Vec<&str> = line.split('|').collect();
            if f.len() != 8 {
                return Err(at(format!(
                    "{} fields in a docparam record, expected 8",
                    f.len()
                )));
            }
            let name = f[1];
            if !valid_document_name(name) {
                return Err(at(format!("invalid document param name `{name}`")));
            }
            if docs.iter().any(|p| p.name == name) {
                return Err(at(format!("document param `{name}` twice")));
            }
            docs.push(parse_param(&f[1..], true).map_err(at)?);
            Ok(())
        }
        "paramcontrol" => {
            // `paramcontrol|<name>`: the text places a control for a
            // declared document param.
            let f: Vec<&str> = line.split('|').collect();
            if f.len() != 2 {
                return Err(at(format!(
                    "{} fields in a paramcontrol record, expected 2",
                    f.len()
                )));
            }
            let p = docs
                .iter_mut()
                .find(|p| p.name == f[1])
                .ok_or_else(|| at(format!("a control for no document param `{}`", f[1])))?;
            p.control = true;
            Ok(())
        }
        "docref" => {
            let f: Vec<&str> = line.split('|').collect();
            if f.len() != 3 {
                return Err(at(format!(
                    "{} fields in a docref record, expected 3",
                    f.len()
                )));
            }
            let eq = last(out, f[1]).map_err(at)?;
            let name = f[2];
            let doc = docs
                .iter()
                .find(|p| p.name == name)
                .ok_or_else(|| at(format!("equation {}: no document param `{name}`", eq.id)))?;
            if eq.params.iter().any(|p| p.name == name) {
                return Err(at(format!("equation {}: param `{name}` twice", eq.id)));
            }
            eq.params.push(doc.clone());
            Ok(())
        }
        "result" => {
            let f: Vec<&str> = line.splitn(6, '|').collect();
            if f.len() != 6 {
                return Err(at(format!(
                    "{} fields in a result record, expected 6",
                    f.len()
                )));
            }
            let eq = last(out, f[1]).map_err(at)?;
            let want = eq.results.len() + 1;
            if f[2] != want.to_string() {
                return Err(at(format!(
                    "equation {}: result `{}`, expected {want}",
                    eq.id, f[2]
                )));
            }
            let n = u32::try_from(want)
                .map_err(|_| at(format!("equation {}: too many results", eq.id)))?;
            eq.results.push(LiveResult {
                n,
                places: places(f[3]).map_err(at)?,
                shown: shown(f[4]).map_err(at)?,
                formula: f[5].to_string(),
            });
            Ok(())
        }
        _ => Err(at(format!("unknown record `{kind}`"))),
    }
}

/// Checks the finished list: every equation has a param (the article finds
/// live equations by their param tokens), and no id is also a widget's.
pub(crate) fn check_all(eqs: &[Equation], widget_ids: &[&str]) -> Result<(), String> {
    for e in eqs {
        if e.params.is_empty() {
            return Err(format!("equation {}: the sidecar records no param", e.id));
        }
        if widget_ids.contains(&e.id.as_str()) {
            return Err(format!("equation {}: the id is also a widget's", e.id));
        }
    }
    Ok(())
}

/// The equation a param or result line names: the last one, which it must
/// follow.
fn last<'a>(out: &'a mut [Equation], id: &str) -> Result<&'a mut Equation, String> {
    match out.last_mut() {
        Some(e) if e.id == id => Ok(e),
        _ => Err(format!("record for `{id}` does not follow its liveeq line")),
    }
}

fn opt(s: &str) -> Option<String> {
    (!s.trim().is_empty()).then(|| s.to_string())
}

fn places(s: &str) -> Result<u32, String> {
    s.parse::<u32>()
        .ok()
        .filter(|p| *p <= MAX_PLACES && s.bytes().all(|b| b.is_ascii_digit()))
        .ok_or_else(|| format!("places `{s}` is not a whole number up to {MAX_PLACES}"))
}

/// A shown value is the article's text: digits, one point, a leading minus.
fn shown(s: &str) -> Result<String, String> {
    let body = s.strip_prefix('-').unwrap_or(s);
    let (int, frac) = body.split_once('.').unwrap_or((body, "0"));
    let digits = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
    if digits(int) && digits(frac) {
        Ok(s.to_string())
    } else {
        Err(format!("shown value `{s}` is not a decimal"))
    }
}

/// `12`, `-1.5`, `.5`, `+2.`: the package's plain decimals, no exponent.
fn plain_decimal(s: &str) -> Option<f64> {
    let body = s.strip_prefix(['+', '-']).unwrap_or(s);
    let (int, frac) = body.split_once('.').unwrap_or((body, ""));
    let ok = !(int.is_empty() && frac.is_empty())
        && int.bytes().all(|b| b.is_ascii_digit())
        && frac.bytes().all(|b| b.is_ascii_digit());
    ok.then(|| s.parse::<f64>().ok()).flatten()
}
