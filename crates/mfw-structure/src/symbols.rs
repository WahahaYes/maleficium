//! Cross-reference symbols of one text, as written: label definitions, ref
//! and cite uses, input edges, bibliography resources. Resolving them across
//! files is the caller's job (it owns the file graph).

use serde::Serialize;

use crate::patterns;
use crate::text::{Lines, strip_comments};

/// A key (or path, as written) and the 1-based line it appears on.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct KeyAt {
    pub key: String,
    pub line: u32,
}

/// One `\input` / `\include` / `\subfile` edge, target as written.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct InputAt {
    pub command: String,
    pub target: String,
    pub line: u32,
}

/// A package (`\usepackage`, `\RequirePackage`) or class (`\documentclass`,
/// `\LoadClass`) the text loads, with its options as written.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PackageAt {
    pub name: String,
    pub class: bool,
    pub options: Option<String>,
    pub line: u32,
}

/// A macro definition (`\newcommand`, `\def`, `\DeclareMathOperator`,
/// `\NewDocumentCommand`, …): name with its backslash, the defining command,
/// the parameter count where the form states one, and the body as written
/// (cut after `MACRO_BODY_MAX` bytes).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MacroAt {
    pub name: String,
    pub command: String,
    pub params: Option<u8>,
    pub body: String,
    pub line: u32,
}

/// Longest macro body kept whole, in bytes. A cut body is always longer.
pub(crate) const MACRO_BODY_MAX: usize = 400;

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Symbols {
    pub labels: Vec<KeyAt>,
    pub refs: Vec<KeyAt>,
    pub cites: Vec<KeyAt>,
    pub inputs: Vec<InputAt>,
    /// Bibliography resources as written (`\bibliography` entries get `.bib`).
    pub bibliographies: Vec<KeyAt>,
    /// Packages and classes, one row per name.
    pub packages: Vec<PackageAt>,
    /// Font names given to fontspec (`\setmainfont`, `\newfontfamily`, …).
    pub fonts: Vec<KeyAt>,
    /// `\write18` shell escapes.
    pub shell_escapes: Vec<KeyAt>,
    /// Macro definitions.
    pub macros: Vec<MacroAt>,
}

/// Comma-separated keys of one match, trimmed, empties and `*` dropped.
fn keys(list: &str) -> impl Iterator<Item = &str> {
    list.split(',')
        .map(str::trim)
        .filter(|k| !k.is_empty() && *k != "*")
}

pub fn symbols(text: &str) -> Symbols {
    let stripped = strip_comments(text);
    let lines = Lines::new(&stripped);
    let at = |m: &regex::Captures| lines.line_of(m.get_match().start());
    let mut s = Symbols::default();
    for m in patterns::LABEL.captures_iter(&stripped) {
        let key = m[1].trim();
        if !key.is_empty() {
            s.labels.push(KeyAt {
                key: key.into(),
                line: at(&m),
            });
        }
    }
    for m in patterns::REF.captures_iter(&stripped) {
        let line = at(&m);
        s.refs.extend(keys(&m[1]).map(|k| KeyAt {
            key: k.into(),
            line,
        }));
    }
    for m in patterns::CITE.captures_iter(&stripped) {
        let line = at(&m);
        s.cites.extend(keys(&m[1]).map(|k| KeyAt {
            key: k.into(),
            line,
        }));
    }
    for m in patterns::INPUT_COMMAND.captures_iter(&stripped) {
        let target = m[2].trim();
        if !target.is_empty() {
            s.inputs.push(InputAt {
                command: m[1].into(),
                target: target.into(),
                line: at(&m),
            });
        }
    }
    for m in patterns::BIBLIOGRAPHY.captures_iter(&stripped) {
        let line = at(&m);
        s.bibliographies.extend(keys(&m[1]).map(|k| KeyAt {
            key: if k.ends_with(".bib") {
                k.into()
            } else {
                format!("{k}.bib")
            },
            line,
        }));
    }
    for m in patterns::ADDBIBRESOURCE.captures_iter(&stripped) {
        let key = m[1].trim();
        if !key.is_empty() {
            s.bibliographies.push(KeyAt {
                key: key.into(),
                line: at(&m),
            });
        }
    }
    s.bibliographies.sort_by_key(|b| b.line);
    for m in patterns::PACKAGE_LOAD.captures_iter(&stripped) {
        let line = at(&m);
        let class = matches!(&m[1], "documentclass" | "LoadClass");
        let options = m.get(2).map(|o| o.as_str().trim().to_string());
        s.packages.extend(keys(&m[3]).map(|name| PackageAt {
            name: name.into(),
            class,
            options: options.clone(),
            line,
        }));
    }
    for m in patterns::FONT_SELECTION.captures_iter(&stripped) {
        let key = m[1].trim();
        if !key.is_empty() {
            s.fonts.push(KeyAt {
                key: key.into(),
                line: at(&m),
            });
        }
    }
    for m in patterns::WRITE18.find_iter(&stripped) {
        s.shell_escapes.push(KeyAt {
            key: String::from("\\write18"),
            line: lines.line_of(m.start()),
        });
    }
    for m in patterns::MACRO_DEFINITION.captures_iter(&stripped) {
        let Some(name) = m.get(2).or(m.get(3)).map(|g| g.as_str()) else {
            continue;
        };
        let command = &m[1];
        if let Some((params, body)) = macro_rest(&stripped, command, m.get_match().end()) {
            s.macros.push(MacroAt {
                name: name.into(),
                command: command.into(),
                params,
                body,
                line: at(&m),
            });
        }
    }
    s
}

/// Skip ASCII whitespace from byte `i`.
fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

/// A balanced `{…}` group starting at byte `i` (after whitespace): its inner
/// text and the byte after the closing brace.
fn brace_group(text: &str, i: usize) -> Option<(&str, usize)> {
    let b = text.as_bytes();
    let start = skip_ws(b, i);
    if b.get(start) != Some(&b'{') {
        return None;
    }
    let mut depth = 0usize;
    let mut j = start;
    while j < b.len() {
        match b[j] {
            b'\\' => j += 1,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some((&text[start + 1..j], j + 1));
                }
            }
            _ => {}
        }
        j += 1;
    }
    None
}

/// A `[…]` group at byte `i` (after whitespace), unnested.
fn bracket_group(text: &str, i: usize) -> Option<(&str, usize)> {
    let b = text.as_bytes();
    let start = skip_ws(b, i);
    if b.get(start) != Some(&b'[') {
        return None;
    }
    let end = start + text[start..].find(']')?;
    Some((&text[start + 1..end], end + 1))
}

fn capped(body: &str) -> String {
    let body = body.trim();
    if body.len() <= MACRO_BODY_MAX {
        return body.to_string();
    }
    format!("{}…", &body[..body.ceil_char_boundary(MACRO_BODY_MAX)])
}

/// The parameters and body after a macro head ending at byte `i`.
fn macro_rest(text: &str, command: &str, i: usize) -> Option<(Option<u8>, String)> {
    match command {
        "def" | "gdef" | "edef" | "xdef" => {
            let open = i + text[i..].find('{')?;
            // Past u8, the count is unknown, as for an unparsable `[n]` below.
            let params = u8::try_from(text[i..open].matches('#').count()).ok();
            let (body, _) = brace_group(text, open)?;
            Some((params, capped(body)))
        }
        "DeclareMathOperator" => brace_group(text, i).map(|(b, _)| (Some(0), capped(b))),
        "NewDocumentCommand"
        | "RenewDocumentCommand"
        | "ProvideDocumentCommand"
        | "DeclareDocumentCommand" => {
            let (_, after_spec) = brace_group(text, i)?;
            brace_group(text, after_spec).map(|(b, _)| (None, capped(b)))
        }
        _ => {
            let (params, i) = match bracket_group(text, i) {
                Some((n, j)) => (n.trim().parse::<u8>().ok(), j),
                None => (Some(0), i),
            };
            let i = bracket_group(text, i).map(|(_, j)| j).unwrap_or(i);
            brace_group(text, i).map(|(b, _)| (params, capped(b)))
        }
    }
}

/// Entry keys of a `.bib` text (`@comment`, `@string`, `@preamble` skipped).
pub(crate) fn bib_keys(text: &str) -> Vec<KeyAt> {
    let lines = Lines::new(text);
    patterns::BIB_ENTRY_HEAD
        .captures_iter(text)
        .filter(|m| {
            !matches!(
                m[1].to_ascii_lowercase().as_str(),
                "comment" | "string" | "preamble"
            )
        })
        .map(|m| KeyAt {
            key: m[2].into(),
            line: lines.line_of(m.get_match().start()),
        })
        .collect()
}
