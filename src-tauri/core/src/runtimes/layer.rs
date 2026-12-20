//! `extends`: a package layered on a built-in's package.
//!
//! A package whose `runtime.json` names `"extends": "<builtin>"` runs as the
//! built-in's files with its own on top (a path it has replaces the
//! built-in's, a new path adds), and the built-in's manifest with its own
//! top-level fields on top: each field it gives replaces the built-in's
//! whole, except `vendored`, whose entries add to the built-in's. Its
//! identity and licence are always its own: the built-in's licence is never
//! inherited. A built-in whose PDF side runs hooks by name
//! (a `pdf` option or a `remote` role) cannot be a base. [`layered`] makes
//! the package the checks, the fold and the approval digest then see, so
//! approval covers the layered result.

use super::MANIFEST;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// The fields a package extending a built-in always gives itself.
pub const OWN: [&str; 5] = ["name", "version", "title", "description", "authors"];

/// The package `reference` runs: `files` layered on the built-in its
/// manifest extends, or `None` when it extends nothing (or its manifest is
/// not readable, which the package check then reports). Messages carry the
/// `runtime <ref>: ` prefix.
pub fn layered(
    reference: &str,
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<Option<BTreeMap<String, Vec<u8>>>, String> {
    let fail = |e: String| format!("runtime {reference}: {e}");
    let Some(own) = files
        .get(MANIFEST)
        .and_then(|b| serde_json::from_slice::<Value>(b).ok())
        .and_then(|v| match v {
            Value::Object(m) => Some(m),
            _ => None,
        })
    else {
        return Ok(None);
    };
    let Some(base_ref) = own.get("extends").map(|e| e.as_str().unwrap_or_default()) else {
        return Ok(None);
    };
    let base = crate::builtins::by_ref(base_ref)
        .ok_or_else(|| fail(format!("extends: `{base_ref}` is not a built-in runtime")))?;
    if let Some(why) = base_refusal(&base.manifest) {
        return Err(fail(format!("extends: {base_ref} cannot be a base: {why}")));
    }
    if let Some(k) = OWN.iter().find(|k| !own.contains_key(**k)) {
        return Err(fail(format!(
            "`{k}` is missing: a runtime extending {base_ref} gives its own {}",
            OWN.join(", ")
        )));
    }
    own_fields_ok(&own).map_err(fail)?;

    let mut manifest: Map<String, Value> = serde_json::from_str(base.manifest_text)
        .map_err(|e| fail(format!("{base_ref}'s runtime.json: {e}")))?;
    manifest.remove("license");
    for (k, v) in &own {
        if k == "vendored" {
            let mut all = manifest
                .get("vendored")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            all.extend(v.as_array().cloned().unwrap_or_default());
            manifest.insert(k.clone(), Value::Array(all));
        } else {
            manifest.insert(k.clone(), v.clone());
        }
    }
    let mut out = base.files.clone();
    for (p, b) in files.iter().filter(|(p, _)| p.as_str() != MANIFEST) {
        out.insert(p.clone(), b.clone());
    }
    let text =
        serde_json::to_vec_pretty(&Value::Object(manifest)).map_err(|e| fail(e.to_string()))?;
    out.insert(MANIFEST.to_string(), text);
    Ok(Some(out))
}

/// Why a built-in cannot be extended: its PDF side runs hooks by its name.
fn base_refusal(m: &super::RuntimeManifest) -> Option<String> {
    if let Some((k, _)) = m
        .options
        .as_ref()
        .and_then(|o| o.properties.iter().find(|(_, s)| s.pdf))
    {
        return Some(format!("its PDF-only option `{k}` runs a hook by its name"));
    }
    if let Some((r, _)) = m.sources.iter().find(|(_, s)| s.remote) {
        return Some(format!("its remote role `{r}` runs a hook by its name"));
    }
    None
}

/// The extender's own vendored libraries list their files.
fn own_fields_ok(own: &Map<String, Value>) -> Result<(), String> {
    for v in own
        .get("vendored")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let listed = |k: &str| match v.get(k) {
            Some(Value::Array(a)) => !a.is_empty(),
            Some(Value::String(s)) => !s.is_empty(),
            _ => false,
        };
        if !listed("files") || !listed("licenseFile") {
            let n = v.get("name").and_then(Value::as_str).unwrap_or("?");
            return Err(format!(
                "vendored {n}: a library the package adds lists its files and licenseFile"
            ));
        }
    }
    Ok(())
}
