//! Dependency checks over a document's symbols: every package or class
//! neither the project nor the bundle provides (all at once, which a compile
//! cannot do: it stops at the first), biblatex needing biber, shell escape, and
//! fontspec fonts. Pure: the caller answers what the bundle carries and which
//! fonts and tools this machine has.

use typed_path::Utf8UnixPathBuf;

use crate::diagnostics::{Diagnostic, Severity};
use crate::symbols::Symbols;

/// What the checks may ask of the caller. `None` means that check cannot run
/// here (no font database) and is skipped.
pub struct CheckEnv<'a> {
    /// Whether the TeX bundle carries a file name (e.g. `amsmath.sty`).
    pub in_bundle: &'a dyn Fn(&str) -> bool,
    /// Whether the project provides a file name the engine would find.
    pub in_project: &'a dyn Fn(&str) -> bool,
    /// Whether a font family (or font file) is installed.
    pub font_installed: Option<&'a dyn Fn(&str) -> bool>,
    /// The dependency that stopped the compile, which is told apart.
    pub missing: Option<&'a str>,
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

/// A warning for each dependency the files' symbols ask for that is not there,
/// in file order; one is reported once, where it is first asked for.
pub fn checks(files: &[(String, &Symbols)], env: &CheckEnv) -> Vec<Diagnostic> {
    let mut out: Vec<Diagnostic> = Vec::new();
    let mut push = |name: &str, path: &str, line, message: String| {
        if env.missing != Some(name) && !out.iter().any(|o| o.message == message) {
            out.push(Diagnostic {
                path: Some(Utf8UnixPathBuf::from(path)),
                line,
                message,
                severity: Severity::Warning,
                external: false,
            });
        }
    };
    let shell_escape = |name: &str| format!("{name} needs shell escape, which is always off");
    for (path, s) in files {
        for p in &s.packages {
            let file = format!("{}.{}", p.name, if p.class { "cls" } else { "sty" });
            if !(env.in_project)(&file) && !(env.in_bundle)(&file) {
                let message = format!("neither the project nor the TeX files have {file}");
                push(&file, path, p.line, message);
            }
            if !p.class && p.name == "biblatex" {
                let backend = biblatex_backend(p.options.as_deref());
                if backend == "biber" {
                    let message = "biber is needed, which Maleficium does not have: \\usepackage[backend=bibtex]{biblatex} compiles from the bundle alone";
                    push("biber", path, p.line, message.to_owned());
                }
            }
            if !p.class && SHELL_ESCAPE_PACKAGES.contains(&p.name.as_str()) {
                push(&p.name, path, p.line, shell_escape(&p.name));
            }
        }
        for w in &s.shell_escapes {
            push(&w.key, path, w.line, shell_escape(&w.key));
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
                    let message = format!("the font {} is not on this computer", f.key);
                    push(&f.key, path, f.line, message);
                }
            }
        }
    }
    out
}
