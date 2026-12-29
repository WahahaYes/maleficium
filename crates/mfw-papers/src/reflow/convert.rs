//! The conversion of a main file to HTML ([`mfw_project::convert`]) with the
//! bindings of [`PACKAGES`], and what its log says. The log's summary names
//! undefined macros and missing files (`N undefined macros[\a, \b]`,
//! `N missing files[x.sty]`) the detail lines may not carry.

use mfw_project::convert::{self, Conversion, ConvertSpec};
use mfw_project::engine::EngineCfg;
use mfw_project::proc::CancelToken;
use mfw_project::tex::Install;

use std::path::Path;

/// The latexml bindings of packages, by file name.
const PACKAGES: [(&str, &str); 2] = [
    (
        "maleficium-interactive.sty.rhai",
        include_str!("../../../../embed-runtime/tex/maleficium-interactive.sty.rhai"),
    ),
    (
        "fontspec.sty.rhai",
        include_str!("../../../../embed-runtime/tex/fontspec.sty.rhai"),
    ),
];

/// Convert `main` (a canonical `.tex` path) under `work`, an empty app-owned
/// scratch directory, as [`convert::run`] does.
pub fn article(
    engine: &EngineCfg,
    main: &Path,
    work: &Path,
    cancel: &CancelToken,
    on: &mut dyn FnMut(Install<'_>),
) -> Conversion {
    let bindings = work.join("bindings");
    if let Err(e) = std::fs::create_dir_all(&bindings).and_then(|()| {
        PACKAGES
            .iter()
            .try_for_each(|(name, text)| std::fs::write(bindings.join(name), text))
    }) {
        return Conversion {
            html: Err(format!("cannot write the converter bindings: {e}")),
            log: String::new(),
        };
    }
    let spec = ConvertSpec {
        engine,
        binding_dir: &bindings,
        input: main,
        out: work,
    };
    convert::run(&spec, cancel, on)
}

/// The error lines of a conversion log: latexml writes one `Error:` or
/// `Fatal:` line per problem (an undefined macro is `Error:undefined:\foo`).
pub(crate) fn log_errors(log: &str) -> Vec<String> {
    log.lines()
        .filter(|l| l.starts_with("Error:") || l.starts_with("Fatal:"))
        .map(|l| l.trim().to_string())
        .collect()
}

/// The undefined macros a conversion log names, grouped with the spots each
/// one owns: one spot per `Error:undefined:\foo` detail line, merged with the
/// summary's `N undefined macros[\foo, \bar]` names (the pinned engine's log
/// carries the summary but no detail lines). Most spots first, ties by name;
/// a summary-only macro has no spot count.
pub(crate) fn undefined_from_log(log: &str) -> Vec<super::article::UndefinedMacro> {
    use std::collections::BTreeMap;
    let mut spots: BTreeMap<String, usize> = BTreeMap::new();
    for line in log.lines() {
        if let Some(rest) = line.strip_prefix("Error:undefined:") {
            let name = rest.split_whitespace().next().unwrap_or_default();
            if !name.is_empty() {
                *spots.entry(name.to_string()).or_default() += 1;
            }
        }
    }
    for name in summary_list(log, "undefined macro", "undefined macros") {
        spots.entry(name).or_default();
    }
    let mut groups: Vec<super::article::UndefinedMacro> = spots
        .into_iter()
        .map(|(name, spots)| super::article::UndefinedMacro { name, spots })
        .collect();
    groups.sort_by(|a, b| b.spots.cmp(&a.spots).then(a.name.cmp(&b.name)));
    groups
}

/// The files a conversion log says the bundle lacks: the summary's
/// `N missing files[x.sty]` names plus `Warning:missing_file:x.sty` lines,
/// first mention order, deduplicated.
pub(crate) fn missing_from_log(log: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in summary_list(log, "missing file", "missing files") {
        if !out.contains(&name) {
            out.push(name);
        }
    }
    for line in log.lines() {
        if let Some(rest) = line.strip_prefix("Warning:missing_file:") {
            let name = rest.split_whitespace().next().unwrap_or_default();
            if !name.is_empty() && !out.contains(&name.to_string()) {
                out.push(name.to_string());
            }
        }
    }
    out
}

/// The bracketed names of a `N <singular>[a, b]` / `N <plural>[a, b]`
/// summary fragment, in order.
fn summary_list(log: &str, singular: &str, plural: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in log.lines() {
        for kind in [singular, plural] {
            let mut rest = line;
            while let Some(at) = rest.find(kind) {
                rest = &rest[at + kind.len()..];
                let bracket = rest.trim_start();
                if let Some(inner) = bracket.strip_prefix('[')
                    && let Some(end) = inner.find(']')
                {
                    for name in inner[..end].split(',') {
                        let name = name.trim().to_string();
                        if !name.is_empty() && !out.contains(&name) {
                            out.push(name);
                        }
                    }
                }
            }
        }
    }
    out
}
