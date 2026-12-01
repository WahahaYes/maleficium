//! The built-in widget runtimes this build embeds: each one's `runtime.json`
//! (beside its source in `embed-runtime/src/<name>/`) and its package (by
//! `npm run build:runtimes`: `index.html` and its parts), folded once into
//! its host document. Every list of built-in kinds derives from this table.

use crate::runtimes::{self, RuntimeManifest};
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// One embedded runtime.
pub struct Builtin {
    /// `<name>@<major>`, as a widget names it.
    pub reference: &'static str,
    pub manifest: RuntimeManifest,
    /// Its `runtime.json` as written: what a runtime extending it layers on.
    pub manifest_text: &'static str,
    /// The package, by path: what a runtime extending it starts from.
    pub files: BTreeMap<String, Vec<u8>>,
    /// The package folded into one document, with no policy yet.
    pub host: String,
}

impl std::fmt::Debug for Builtin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.reference)
    }
}

// Ref, manifest and host of each built-in, one per `embed-runtime/src/<name>/`
// folder with a `runtime.json` (build.rs). The licence boundary test
// (`tests/embed_boundary.rs`) checks every path.
/// One embedded package's files: its path and bytes.
type PackageFiles = &'static [(&'static str, &'static [u8])];
include!(concat!(env!("OUT_DIR"), "/builtins.rs"));

/// Every built-in, by name. An embedded manifest that does not
/// parse is a build defect the tests catch, so it panics.
pub fn all() -> &'static [Builtin] {
    static ALL: OnceLock<Vec<Builtin>> = OnceLock::new();
    ALL.get_or_init(|| {
        EMBEDDED
            .iter()
            .map(|&(reference, manifest, files)| {
                let files: BTreeMap<String, Vec<u8>> = files
                    .iter()
                    .map(|(p, b)| (p.to_string(), b.to_vec()))
                    .collect();
                let host = crate::bundle::fold::inline_bundle(&files)
                    .unwrap_or_else(|e| panic!("{reference}: {e}"))
                    .html;
                Builtin {
                    reference,
                    manifest: runtimes::parse_builtin(reference, manifest)
                        .unwrap_or_else(|e| panic!("{e}")),
                    manifest_text: manifest,
                    files,
                    host,
                }
            })
            .collect()
    })
}

pub fn by_ref(reference: &str) -> Option<&'static Builtin> {
    all().iter().find(|b| b.reference == reference)
}

pub fn by_name(name: &str) -> Option<&'static Builtin> {
    all().iter().find(|b| b.manifest.name == name)
}

/// The host document of the built-in `reference` names.
pub(crate) fn host(reference: &str) -> Option<&'static str> {
    by_ref(reference).map(|b| b.host.as_str())
}

#[cfg(test)]
mod tests;
