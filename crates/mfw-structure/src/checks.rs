//! Pre-compile dependency checks over a document's symbols: every package
//! or class neither the project nor the bundle provides (all at once, which
//! a compile cannot do: it stops at the first), biblatex needing biber,
//! shell escape, and fontspec fonts. Pure: the caller answers what the
//! bundle carries and which fonts and tools this machine has.

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use typed_path::Utf8UnixPathBuf;

use crate::symbols::Symbols;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum CheckKind {
    /// Neither the project nor the TeX bundle has this package or class.
    NotInBundle,
    /// The document needs a program outside the bundle.
    ExternalTool,
    /// The document needs shell escape, which compiles never enable.
    ShellEscape,
    /// A fontspec font this machine does not have.
    SystemFont,
}

/// One pre-compile finding, where the document asks for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Finding {
    pub kind: CheckKind,
    /// The package, class, tool or font the document asks for.
    pub name: String,
    /// Root-relative file and 1-based line of the request.
    #[ts(as = "String")]
    pub path: Utf8UnixPathBuf,
    pub line: u32,
    /// A change that removes the need, when one exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub suggestion: Option<String>,
}

/// What the checks may ask of the caller. `None` means that check cannot run
/// here (no font database) and is skipped.
pub struct CheckEnv<'a> {
    /// Whether the TeX bundle carries a file name (e.g. `amsmath.sty`).
    pub in_bundle: &'a dyn Fn(&str) -> bool,
    /// Whether the project provides a file name the engine would find.
    pub in_project: &'a dyn Fn(&str) -> bool,
    /// Whether a font family (or font file) is installed.
    pub font_installed: Option<&'a dyn Fn(&str) -> bool>,
}

/// Packages that only work with shell escape.
pub const SHELL_ESCAPE_PACKAGES: &[&str] = &[
    "minted",
    "pythontex",
    "svg",
    "gnuplottex",
    "auto-pst-pdf",
    "bashful",
    "shellesc",
];

/// `backend=<x>` from a biblatex option list; biblatex's default is biber.
fn biblatex_backend(options: Option<&str>) -> &str {
    options
        .into_iter()
        .flat_map(|o| o.split(','))
        .find_map(|kv| {
            let (k, v) = kv.split_once('=')?;
            (k.trim() == "backend").then(|| v.trim())
        })
        .unwrap_or("biber")
}

/// Findings for each file's symbols, in file order; a name is reported once,
/// where it is first asked for.
pub fn precompile_checks(files: &[(String, &Symbols)], env: &CheckEnv) -> Vec<Finding> {
    let mut out: Vec<Finding> = Vec::new();
    let mut push = |f: Finding| {
        if !out.iter().any(|o| o.kind == f.kind && o.name == f.name) {
            out.push(f);
        }
    };
    let at = |kind, name: &str, path: &str, line, suggestion: Option<&str>| Finding {
        kind,
        name: name.to_string(),
        path: Utf8UnixPathBuf::from(path),
        line,
        suggestion: suggestion.map(str::to_string),
    };
    for (path, s) in files {
        for p in &s.packages {
            let file = format!("{}.{}", p.name, if p.class { "cls" } else { "sty" });
            if !(env.in_project)(&file) && !(env.in_bundle)(&file) {
                push(at(CheckKind::NotInBundle, &file, path, p.line, None));
            }
            if !p.class && p.name == "biblatex" {
                let backend = biblatex_backend(p.options.as_deref());
                if backend == "biber" {
                    push(at(
                        CheckKind::ExternalTool,
                        "biber",
                        path,
                        p.line,
                        Some(
                            "\\usepackage[backend=bibtex]{biblatex} compiles from the bundle alone",
                        ),
                    ));
                }
            }
            if !p.class && SHELL_ESCAPE_PACKAGES.contains(&p.name.as_str()) {
                push(at(CheckKind::ShellEscape, &p.name, path, p.line, None));
            }
        }
        for w in &s.shell_escapes {
            push(at(CheckKind::ShellEscape, &w.key, path, w.line, None));
        }
        if let Some(installed) = env.font_installed {
            for f in &s.fonts {
                let file_like = f.key.contains('.');
                let found = if file_like {
                    (env.in_project)(&f.key) || (env.in_bundle)(&f.key)
                } else {
                    installed(&f.key)
                };
                if !found {
                    push(at(CheckKind::SystemFont, &f.key, path, f.line, None));
                }
            }
        }
    }
    out
}
