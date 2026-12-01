//! `extends`: a package layered on a built-in's package.
//!
//! A package whose `runtime.json` names `"extends": "<builtin>"` runs as the
//! built-in's files with its own on top (a path it has replaces the
//! built-in's, a new path adds), and the built-in's manifest with its own
//! top-level fields on top: each field it gives replaces the built-in's
//! whole, except `vendored`, whose entries add to the built-in's. Its
//! identity is always its own. Fields it inherits keep the meaning the
//! built-in gives them (contract 2's repeated roles, option formats, poster
//! strategy); fields it gives are checked as a package's. A built-in whose
//! PDF side runs hooks by name (a `pdf` option or a `remote` role) cannot be
//! a base. [`layered`] makes the package the checks, the scan, the fold and
//! the approval digest then see, so approval covers the layered result.

use super::MANIFEST;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// The fields a package extending a built-in always gives itself.
pub const OWN: [&str; 7] = [
    "contract",
    "name",
    "version",
    "title",
    "description",
    "authors",
    "license",
];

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
    own_fields_ok(&own, base_ref).map_err(fail)?;

    let mut manifest: Map<String, Value> = serde_json::from_str(base.manifest_text)
        .map_err(|e| fail(format!("{base_ref}'s runtime.json: {e}")))?;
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

/// The extender's own fields use none of contract 2's additions, and its
/// own vendored libraries list their files.
fn own_fields_ok(own: &Map<String, Value>, base: &str) -> Result<(), String> {
    let only = |what: String| {
        Err(format!(
            "{what} needs contract 2, which only built-ins use; inherit it from {base} instead"
        ))
    };
    if own.contains_key("poster") {
        return only("poster".to_string());
    }
    let objects = |v: Option<&Value>| -> Vec<(String, Map<String, Value>)> {
        v.and_then(Value::as_object)
            .map(|o| {
                o.iter()
                    .filter_map(|(k, v)| v.as_object().map(|m| (k.clone(), m.clone())))
                    .collect()
            })
            .unwrap_or_default()
    };
    let on = |m: &Map<String, Value>, k: &str| m.get(k).is_some_and(|v| v != &Value::Bool(false));
    for (r, s) in objects(own.get("sources")) {
        for k in ["repeat", "remote"] {
            if on(&s, k) {
                return only(format!("sources.{r}.{k}"));
            }
        }
    }
    for (k, o) in objects(own.get("options").and_then(|o| o.get("properties"))) {
        if o.contains_key("format") {
            return only(format!("options.{k}.format"));
        }
        if on(&o, "pdf") {
            return only(format!("options.{k}.pdf"));
        }
    }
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
