//! Engine log → `file:line` diagnostics, rebased onto the project root.
//!
//! `root` and `base` (the directory the engine ran in) are only used to
//! resolve paths: results carry root-relative paths, never absolute ones.
//! Entries that resolve outside the root are flagged `external` and carry
//! no path at all. Repeats (the engine reruns TeX and re-reports) collapse
//! to their first occurrence.
//!
//! `root` and `base` are native paths of whichever OS ran the engine, and
//! the root's own form picks the path rules (`C:\` or UNC → Windows, both
//! separators; otherwise Unix). That keeps this crate host-independent: the
//! Windows cases are tested on every OS.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use typed_path::{Utf8TypedPath, Utf8TypedPathBuf, Utf8UnixPath, Utf8UnixPathBuf};

use crate::patterns;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Diagnostic {
    /// Root-relative source path; `None` when `external`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(as = "Option<String>", optional)]
    pub path: Option<Utf8UnixPathBuf>,
    pub line: u32,
    pub message: String,
    pub severity: Severity,
    /// The source resolves outside the project root.
    pub external: bool,
}

/// `file` (absolute, or relative to `base`) as a root-relative `/`-path, or
/// `None` when it resolves outside `root`. Lexical: `..` never climbs past
/// the filesystem root.
fn root_relative(
    file: &str,
    root: &Utf8TypedPathBuf,
    base: &Utf8TypedPathBuf,
) -> Option<Utf8UnixPathBuf> {
    let abs = base.join(file).normalize();
    let rel = abs.strip_prefix(root.as_str()).ok()?;
    Some(rel.components().map(|c| c.as_str()).collect())
}

/// XeTeX font tracing (`\XeTeXtracingfonts=1`, set by libertine.sty under
/// XeTeX): each trace line arrives as its own warning. Neither the request
/// nor its resolution is actionable, so both shapes are dropped.
fn is_font_trace(message: &str) -> bool {
    patterns::FONT_TRACE_REQUEST.is_match(message) || patterns::FONT_TRACE_TARGET.is_match(message)
}

/// The file of the project the engine read as `named`, which it prints as the
/// document wrote it: that very file, else the one with `.tex` added. When
/// neither `is_file`, `named` itself if it ends in `.tex`. `None` for a file the
/// compile makes: the project may hold an old one of that name.
fn file_read(
    named: Utf8UnixPathBuf,
    is_file: &dyn Fn(&Utf8UnixPath) -> bool,
) -> Option<Utf8UnixPathBuf> {
    if let Some("aux" | "bbl" | "toc" | "lof" | "lot" | "out") = named.extension() {
        return None;
    }
    if is_file(&named) {
        return Some(named);
    }
    let with_tex = Utf8UnixPathBuf::from(format!("{named}.tex"));
    if is_file(&with_tex) {
        return Some(with_tex);
    }
    named.as_str().ends_with(".tex").then_some(named)
}

/// The errors and warnings of an engine log that name a file and a line.
/// `is_file` says whether a root-relative path is a file of the project.
pub fn diagnostics(
    log: &str,
    root: &str,
    base: &str,
    is_file: &dyn Fn(&Utf8UnixPath) -> bool,
) -> Vec<Diagnostic> {
    let root = Utf8TypedPath::derive(root).normalize();
    let base = Utf8TypedPath::derive(base).normalize();
    let mut all: Vec<Diagnostic> = Vec::new();
    for line in log.lines() {
        let found = patterns::LOG_FILE_LINE.captures(line);
        if found.as_ref().is_some_and(|m| is_font_trace(&m[4])) {
            continue;
        }
        let placed = found.and_then(|m| {
            if m.get(1).is_none() && !m[2].ends_with(".tex") {
                return None;
            }
            let path = match root_relative(&m[2], &root, &base) {
                Some(named) => Some(file_read(named, is_file)?),
                None => None,
            };
            Some((m, path))
        });
        match placed {
            Some((m, path)) => {
                let message = m[4].to_string();
                let severity = if m.get(1).is_some_and(|s| s.as_str() == "warning") {
                    Severity::Warning
                } else {
                    Severity::Error
                };
                let Some(nr): Option<u32> = m[3].parse().ok() else {
                    continue;
                };
                all.push(Diagnostic {
                    external: path.is_none(),
                    path,
                    line: nr,
                    message,
                    severity,
                });
            }
            // A `file:line:` with no message continues below: fold it in.
            // Anything else stays out, so it cannot stick to the previous one.
            None => {
                if let Some(last) = all.last_mut() {
                    let rest = line.trim();
                    if last.message.is_empty() && !rest.is_empty() {
                        last.message.push_str(rest);
                    }
                }
            }
        }
    }
    let mut seen = HashSet::new();
    all.into_iter()
        .filter(|d| !d.message.trim().is_empty())
        .filter(|d| seen.insert((d.path.clone(), d.line, d.message.clone(), d.severity)))
        .collect()
}

/// A LaTeX warning that only TeX's own transcript carries: the engine's
/// console never shows it on a successful compile. It names a key and, for
/// uses, the input line, but not the file; callers place it through the
/// project's index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TexWarning {
    pub kind: TexWarningKind,
    pub key: String,
    pub line: Option<u32>,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TexWarningKind {
    UndefinedReference,
    UndefinedCitation,
    DuplicateLabel,
}

/// TeX's log width: a longer line continues on the next.
const TEX_LOG_WIDTH: usize = 79;

/// The reference, citation and label warnings in a TeX transcript, first
/// occurrence of each.
pub fn tex_warnings(log: &str) -> Vec<TexWarning> {
    let mut joined: Vec<String> = Vec::new();
    let mut continues = false;
    for line in log.lines() {
        match joined.last_mut() {
            Some(last) if continues => last.push_str(line),
            _ => joined.push(line.to_string()),
        }
        continues = line.chars().count() == TEX_LOG_WIDTH;
    }
    let mut seen = HashSet::new();
    joined
        .iter()
        .filter_map(|l| {
            let m = patterns::TEX_WARNING.captures(l)?;
            let (kind, key, line) = match (m.get(1).map(|k| k.as_str()), m.get(4)) {
                (Some("Reference"), _) => {
                    (TexWarningKind::UndefinedReference, &m[2], m[3].parse().ok())
                }
                (Some(_), _) => (TexWarningKind::UndefinedCitation, &m[2], m[3].parse().ok()),
                (None, Some(label)) => (TexWarningKind::DuplicateLabel, label.as_str(), None),
                (None, None) => return None,
            };
            let message = m[0].trim_start_matches("LaTeX Warning: ").to_string();
            Some(TexWarning {
                kind,
                key: key.to_string(),
                line,
                message,
            })
        })
        .filter(|w| seen.insert((w.kind, w.key.clone(), w.line)))
        .collect()
}
