//! Go-to-definition over the index: what a position on a line refers to
//! (a label key, a citation key, a macro, an input target), and where that
//! is defined, with a one-line summary for hover.

use crate::patterns;
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use typed_path::Utf8UnixPathBuf;

use crate::ProjectIndex;
use crate::graph::{dir_of, resolve_input};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum RefKind {
    /// A `\ref`-family or `\label` key.
    Label,
    /// A `\cite`-family key.
    Citation,
    /// A control sequence (`\name`).
    Macro,
    /// An `\input` / `\include` / `\subfile` target.
    Input,
}

/// What sits under a position: its kind and key as written (a macro keeps
/// its backslash; an input keeps its command for name resolution).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RefAt {
    pub kind: RefKind,
    pub key: String,
    /// `input`, `include` or `subfile` for an input target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub command: Option<String>,
}

/// One place a reference is defined.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct Definition {
    #[ts(as = "String")]
    pub rel: Utf8UnixPathBuf,
    pub line: u32,
    /// For hover: the defining line, a bib entry summary, the macro
    /// definition, or the input file's first line.
    pub summary: String,
}

/// A lookup's answer: what was looked up, and every definition found
/// (several for a duplicate key; none for an undefined one).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct Lookup {
    #[serde(rename = "ref")]
    #[ts(rename = "ref")]
    pub reference: RefAt,
    pub definitions: Vec<Definition>,
}

/// Byte offset of UTF-16 column `col` in `line` (clamped to the end).
fn byte_at(line: &str, col: u32) -> usize {
    let mut units = 0u32;
    for (i, c) in line.char_indices() {
        if units >= col {
            return i;
        }
        // necro-allow rust/lossy-cast: a char's UTF-16 length is 1 or 2
        units += c.len_utf16() as u32;
    }
    line.len()
}

/// What the text at UTF-16 column `col` of `line` refers to, if anything.
/// Inside a key list (`\cite{a,b}`) the key under the column is taken.
pub fn ref_at(line: &str, col: u32) -> Option<RefAt> {
    let at = byte_at(line, col);
    for m in patterns::KEYED_COMMAND.captures_iter(line) {
        let whole = m.get_match();
        if at < whole.start() || at > whole.end() {
            continue;
        }
        let cmd = &m[1];
        let Some(list) = m.get(2) else { continue };
        let (kind, command) = match cmd {
            "input" | "include" | "subfile" => (RefKind::Input, Some(cmd.to_string())),
            "label" => (RefKind::Label, None),
            c if c.contains("cite") => (RefKind::Citation, None),
            _ => (RefKind::Label, None),
        };
        if kind == RefKind::Input {
            let key = list.as_str().trim();
            return (!key.is_empty()).then(|| RefAt {
                kind,
                key: key.into(),
                command,
            });
        }
        // The key under the column, else the first key of the list.
        let mut offset = list.start();
        let mut first = None;
        for part in list.as_str().split(',') {
            let key = part.trim();
            let (s, e) = (offset, offset + part.len());
            offset = e + 1;
            if key.is_empty() {
                continue;
            }
            first.get_or_insert(key);
            if at >= s && at <= e {
                return Some(RefAt {
                    kind,
                    key: key.into(),
                    command: None,
                });
            }
        }
        return first.map(|k| RefAt {
            kind,
            key: k.into(),
            command: None,
        });
    }
    patterns::MACRO_NAME
        .find_iter(line)
        .find(|m| at >= m.start() && at <= m.end())
        .map(|m| RefAt {
            kind: RefKind::Macro,
            key: m.as_str().into(),
            command: None,
        })
}

fn line_of(text: &str, line: u32) -> &str {
    text.lines()
        .nth(line.saturating_sub(1) as usize)
        .unwrap_or("")
        .trim()
}

/// `Author — Title (year)` from the entry starting at `line` of a bib text.
fn bib_summary(text: &str, line: u32) -> String {
    let start = text
        .split_inclusive('\n')
        .take(line.saturating_sub(1) as usize)
        .map(str::len)
        .sum::<usize>();
    let rest = &text[start.min(text.len())..];
    let end = rest.find("\n@").unwrap_or(rest.len());
    let entry = &rest[..end];
    let (mut author, mut title, mut year) = (None, None, None);
    for c in patterns::BIB_SUMMARY_FIELD.captures_iter(entry) {
        let v = c
            .get(2)
            .or(c.get(3))
            .or(c.get(4))
            .map(|m| m.as_str().split_whitespace().collect::<Vec<_>>().join(" "));
        match c[1].to_ascii_lowercase().as_str() {
            "author" => author = author.or(v),
            "title" => title = title.or(v),
            _ => year = year.or(v),
        }
    }
    let mut out = String::new();
    if let Some(a) = author {
        out.push_str(&a);
        out.push_str(" — ");
    }
    out.push_str(&title.unwrap_or_else(|| line_of(text, line).to_string()));
    if let Some(y) = year {
        out.push_str(&format!(" ({y})"));
    }
    out
}

/// Where `r` is defined. `main` scopes input resolution to its directory
/// (the engine's); without one, inputs resolve from the root.
pub fn lookup(index: &ProjectIndex, r: &RefAt, main: Option<&str>) -> Lookup {
    let maps = index.maps();
    let text_of = |rel: &str| index.get(rel).and_then(|f| f.text).unwrap_or("");
    let definitions = match r.kind {
        RefKind::Label => maps
            .labels
            .get(&r.key)
            .map(|v| {
                v.iter()
                    .map(|l| Definition {
                        rel: l.rel.clone(),
                        line: l.line,
                        summary: line_of(text_of(l.rel.as_str()), l.line).to_string(),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        RefKind::Citation => maps
            .bib_entries
            .get(&r.key)
            .map(|v| {
                v.iter()
                    .map(|l| Definition {
                        rel: l.rel.clone(),
                        line: l.line,
                        summary: bib_summary(text_of(l.rel.as_str()), l.line),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        RefKind::Macro => maps
            .macros
            .get(&r.key)
            .map(|v| {
                v.iter()
                    .map(|d| Definition {
                        rel: d.rel.clone(),
                        line: d.line,
                        summary: match d.params {
                            Some(n) if n > 0 => {
                                format!("\\{}{{{}}}[{}]{{{}}}", d.command, r.key, n, d.body)
                            }
                            _ => format!("\\{}{{{}}}{{{}}}", d.command, r.key, d.body),
                        },
                    })
                    .collect()
            })
            .unwrap_or_default(),
        RefKind::Input => {
            let dir = main.map(dir_of).unwrap_or("");
            let cmd = r.command.as_deref().unwrap_or("input");
            resolve_input(index, dir, cmd, &r.key)
                .filter(|rel| index.get(rel).is_some())
                .map(|rel| {
                    let summary = text_of(&rel)
                        .lines()
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    vec![Definition {
                        rel: Utf8UnixPathBuf::from(rel),
                        line: 1,
                        summary,
                    }]
                })
                .unwrap_or_default()
        }
    };
    Lookup {
        reference: r.clone(),
        definitions,
    }
}
