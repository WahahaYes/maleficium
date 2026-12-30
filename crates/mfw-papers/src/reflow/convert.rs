//! The conversion of a main file to HTML ([`mfw_project::convert`]) with the
//! bindings of [`PACKAGES`], and what its log says. The log is a summary: it
//! names undefined macros and missing files, and only counts other errors.

use mfw_project::convert::{self, Conversion, ConvertSpec};
use mfw_project::engine::EngineCfg;
use mfw_project::proc::CancelToken;
use mfw_project::tex::Install;

use std::collections::BTreeSet;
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

/// The names in the log's summary, such as `\a` and `\b` in
/// `2 undefined macros[\a, \b]`, where `what` is `undefined macro`.
pub(crate) fn named(log: &str, what: &str) -> BTreeSet<String> {
    log.split(what)
        .skip(1)
        .filter_map(|rest| {
            let list = rest.strip_prefix('s').unwrap_or(rest).strip_prefix('[')?;
            Some(list.split_once(']')?.0.split(','))
        })
        .flatten()
        .map(|name| name.trim().to_string())
        .collect()
}
