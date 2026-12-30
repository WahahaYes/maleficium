//! Document outline of one text: O(text) scan.
//!
//! Sections carry the hierarchy; labels, floats, and \input boundaries ride
//! along as non-hierarchical marker rows at the current section level (the
//! indent column stays a pure section tree).

use serde::Serialize;
use ts_rs::TS;

use crate::patterns;
use crate::text::{Lines, base_name, strip_comments};

/// Rows past this cap are counted in `Outline::truncated`, not returned.
const MAX_OUTLINE_ENTRIES: usize = 1000;

/// What a row IS: a sectioning command, or a marker riding the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum OutlineKind {
    Section,
    Label,
    Figure,
    Table,
    Input,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
pub struct OutlineEntry {
    pub level: u8,
    pub title: String,
    pub line: u32,
    pub kind: OutlineKind,
    /// Marker detail: label key, float graphics file, or input path.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Outline {
    pub entries: Vec<OutlineEntry>,
    /// Rows dropped by the cap.
    pub truncated: usize,
}

/// How far past `\begin{...}` the matching `\end` may start.
const FLOAT_BODY_MAX: usize = 2000;

fn within(s: &str, min: usize, max: usize) -> bool {
    let n = s.chars().count();
    n >= min && n <= max
}

/// Titles are display text: keep formatted text, drop short math spans and
/// bare commands, collapse whitespace.
fn clean_title(raw: &str) -> String {
    let s = patterns::TEXT_FORMAT.replace_all(raw, "$1");
    let s = patterns::INLINE_MATH.replace_all(&s, |c: &regex::Captures| {
        if c[0].chars().count() <= 82 {
            String::new()
        } else {
            c[0].to_string()
        }
    });
    let s = patterns::COMMAND_AND_SPACE.replace_all(&s, "");
    let s = s.replace(['{', '}'], "");
    patterns::WHITESPACE.replace_all(&s, " ").trim().to_string()
}

struct Raw {
    offset: usize,
    kind: OutlineKind,
    level: Option<u8>,
    title: String,
    detail: Option<String>,
}

/// Each float: its span in `stripped` and the env name.
fn floats(stripped: &str) -> Vec<(usize, usize, &'static str)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(m) = patterns::FLOAT_BEGIN.captures_at(stripped, from) {
        let whole = m.get_match();
        let env: &'static str = if &m[1] == "figure" { "figure" } else { "table" };
        let body_start = whole.end();
        let needle = format!("\\end{{{}", env);
        let end = stripped[body_start..]
            .match_indices(&needle)
            .take_while(|(i, _)| *i <= FLOAT_BODY_MAX)
            .find_map(|(i, _)| {
                let after = body_start + i + needle.len();
                let rest = &stripped[after..];
                if rest.starts_with('}') {
                    Some(after + 1)
                } else if rest.starts_with("*}") {
                    Some(after + 2)
                } else {
                    None
                }
            });
        match end {
            Some(e) => {
                out.push((whole.start(), e, env));
                from = e;
            }
            None => from = whole.end(),
        }
    }
    out
}

pub fn outline(text: &str) -> Outline {
    let stripped = strip_comments(text);
    let lines = Lines::new(&stripped);
    let mut raws: Vec<Raw> = Vec::new();

    for m in patterns::SECTION.captures_iter(&stripped) {
        let body = &m[2];
        if !within(body, 1, 200) {
            continue;
        }
        let level = match &m[1] {
            "chapter" => 0,
            "section" => 1,
            "subsection" => 2,
            "subsubsection" => 3,
            _ => 4,
        };
        let title = clean_title(body);
        raws.push(Raw {
            offset: m.get_match().start(),
            kind: OutlineKind::Section,
            level: Some(level),
            title: if title.is_empty() {
                "(untitled)".into()
            } else {
                title
            },
            detail: None,
        });
    }

    let spans = floats(&stripped);
    // Float-body labels are claimed by their float: listing them again would
    // double the same key.
    let in_float = |off: usize| spans.iter().any(|&(a, b, _)| off > a && off < b);

    for m in patterns::LABEL.captures_iter(&stripped) {
        let key = m[1].trim();
        let off = m.get_match().start();
        if !within(&m[1], 1, 120) || in_float(off) {
            continue;
        }
        raws.push(Raw {
            offset: off,
            kind: OutlineKind::Label,
            level: None,
            title: if key.is_empty() {
                "(unlabeled)".into()
            } else {
                key.into()
            },
            detail: Some(key.into()),
        });
    }

    for &(a, b, env) in &spans {
        let body = &stripped[a..b];
        let cap = patterns::CAPTION
            .captures(body)
            .map(|c| c[1].to_string())
            .filter(|c| within(c, 0, 160))
            .unwrap_or_default();
        let gfx = patterns::INCLUDEGRAPHICS
            .captures(body)
            .map(|c| c[1].trim().to_string())
            .filter(|g| within(g, 1, 160))
            .unwrap_or_default();
        let mut title = clean_title(cap.trim());
        if title.is_empty() {
            title = if gfx.is_empty() {
                format!("({})", env)
            } else {
                base_name(&gfx).to_string()
            };
        }
        raws.push(Raw {
            offset: a,
            kind: if env == "figure" {
                OutlineKind::Figure
            } else {
                OutlineKind::Table
            },
            level: None,
            title,
            detail: if gfx.is_empty() { None } else { Some(gfx) },
        });
    }

    for m in patterns::INPUT_OR_INCLUDE.captures_iter(&stripped) {
        if !within(&m[1], 1, 160) {
            continue;
        }
        let rel = m[1].trim();
        raws.push(Raw {
            offset: m.get_match().start(),
            kind: OutlineKind::Input,
            level: None,
            title: base_name(rel).to_string(),
            detail: Some(rel.to_string()),
        });
    }

    raws.sort_by_key(|r| r.offset);
    let total = raws.len();
    let mut entries = Vec::with_capacity(total.min(MAX_OUTLINE_ENTRIES));
    let mut current = 1u8;
    for r in raws {
        if let Some(l) = r.level {
            current = l;
        }
        if entries.len() == MAX_OUTLINE_ENTRIES {
            break;
        }
        entries.push(OutlineEntry {
            level: r.level.unwrap_or(current),
            title: r.title,
            line: lines.line_of(r.offset),
            kind: r.kind,
            detail: r.detail,
        });
    }
    Outline {
        truncated: total - entries.len(),
        entries,
    }
}
