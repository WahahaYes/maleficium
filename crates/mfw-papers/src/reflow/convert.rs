//! The conversion of a main file to HTML ([`mfw_project::convert`]) with the
//! bindings of [`PACKAGES`], and what its log says. The log's summary names
//! undefined macros and missing files (`N undefined macros[\a, \b]`,
//! `N missing files[x.sty]`) the detail lines may not carry.

use mfw_project::Dirs;
use mfw_project::convert::{self, Conversion, ConvertSpec};
use mfw_project::engine::{self, EngineCfg};
use mfw_project::proc::CancelToken;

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
/// scratch directory; `cancel` stops it.
pub fn article(
    dirs: &Dirs,
    engine: &EngineCfg,
    main: &Path,
    work: &Path,
    cancel: &CancelToken,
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
        cache: &engine::cache_dir(dirs),
        bundle_url: engine::BUNDLE_URL,
        binding_dir: &bindings,
        input: main,
        out: work,
    };
    convert::run(&spec, cancel)
}

/// The error lines of a conversion log: latexml writes one `Error:` or
/// `Fatal:` line per problem (an undefined macro is `Error:undefined:\foo`).
pub fn log_errors(log: &str) -> Vec<String> {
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
pub fn undefined_from_log(log: &str) -> Vec<super::article::UndefinedMacro> {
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
pub fn missing_from_log(log: &str) -> Vec<String> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_errors_keep_errors_and_fatals_only() {
        let log = "Status:conversion:2\nWarning:missing_file:x.sty\nError:undefined:\\foo The token \\foo is not defined\nInfo:x\nFatal:timeout:1 bye\n";
        assert_eq!(
            log_errors(log),
            [
                "Error:undefined:\\foo The token \\foo is not defined",
                "Fatal:timeout:1 bye"
            ]
        );
    }

    fn undefined_names(groups: &[super::super::article::UndefinedMacro]) -> Vec<(&str, usize)> {
        groups.iter().map(|g| (g.name.as_str(), g.spots)).collect()
    }

    #[test]
    fn undefined_detail_lines_group_by_macro_with_spots() {
        let log = "Error:undefined:\\ff The token \\ff is not defined\nError:undefined:\\ff The token \\ff is not defined\nError:undefined:\\eolang The token \\eolang is not defined\n";
        assert_eq!(
            undefined_names(&undefined_from_log(log)),
            [("\\ff", 2), ("\\eolang", 1)]
        );
    }

    #[test]
    fn the_pinned_engine_summary_names_macros_without_detail_lines() {
        // Verbatim from converting the origin paper (e2e/fixtures/vendored/
        // on-the-origin-of-objects): its log carries the summary only.
        let log = "3 warnings; 1 error; 1 undefined macro[\\eolang]\nConversion complete: 3 warnings; 1 error; 1 undefined macro[\\eolang]\n";
        assert_eq!(undefined_names(&undefined_from_log(log)), [("\\eolang", 0)]);
        let plural = "4 errors; 4 undefined macros[\\eolang, \\ff, \\lst, \\normalem]\n";
        assert_eq!(
            undefined_names(&undefined_from_log(plural)),
            [
                ("\\eolang", 0),
                ("\\ff", 0),
                ("\\lst", 0),
                ("\\normalem", 0)
            ]
        );
        // Detail lines and the summary merge: lines own the spot counts.
        let both = format!("Error:undefined:\\ff The token \\ff is not defined\n{plural}");
        assert_eq!(
            undefined_names(&undefined_from_log(&both)),
            [
                ("\\ff", 1),
                ("\\eolang", 0),
                ("\\lst", 0),
                ("\\normalem", 0)
            ]
        );
    }

    #[test]
    fn missing_files_come_from_the_summary_and_missing_file_warnings() {
        let log = "1 warning; 2 missing files[eolang.sty, to-be-determined.sty]\nWarning:missing_file:minted.sty cannot find it\n";
        assert_eq!(
            missing_from_log(log),
            ["eolang.sty", "to-be-determined.sty", "minted.sty"]
        );
        assert!(missing_from_log("No obvious problems\n").is_empty());
    }

    #[test]
    fn the_engine_gets_the_bindings_of_the_packages() {
        let engine = EngineCfg {
            exe: Some(mfw_project::testing::fake_engine()),
            ..Default::default()
        };
        let work = mfw_project::test_scratch::dir("convert-bindings");
        std::fs::create_dir_all(&work).unwrap();
        for (name, text) in PACKAGES {
            let script = serde_json::json!({ "convert": [
                {"write": {"path": "{out}", "copy": format!("bindings/{name}")}},
            ]});
            std::fs::write(work.join("fake-engine.jsonl"), script.to_string()).unwrap();
            let c = article(
                &Dirs::scratch(),
                &engine,
                &work.join("main.tex"),
                &work,
                &CancelToken::new(),
            );
            assert_eq!(c.html.unwrap(), text);
        }
    }
}
