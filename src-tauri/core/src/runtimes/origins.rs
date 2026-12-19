//! The origins a runtime may declare: the check every origin passes, and
//! where they come from: a package's `runtime.json`, an html folder's
//! `widget.json`, and its widgets' `framedomains`/`resourcedomains` macro
//! options. Every origin lands verbatim in a content security policy.

use crate::Core;
use crate::widgets::{BUNDLE_MANIFEST, MAX_MANIFEST_BYTES, WidgetCsp, WidgetOption};

/// The most origins one runtime may declare, all directives together.
pub const MAX_ORIGINS: usize = 16;
/// The longest origin accepted: `https://`, a full-length DNS name, a port.
const MAX_ORIGIN_LEN: usize = 8 + 253 + 6;

/// One declared origin: `https://` then a lowercase DNS name (or IPv4
/// address) of 1-63 character labels, and an optional port 1-65535 written
/// without leading zeros. Nothing else: no other scheme (`http:`, `data:`,
/// `blob:`, `javascript:`), no wildcard, no credentials, path, query or
/// trailing dot, and no character that could end a directive or a policy.
/// The origin lands verbatim in a content security policy.
pub(crate) fn origin_ok(s: &str) -> bool {
    if s.len() > MAX_ORIGIN_LEN {
        return false;
    }
    let Some(rest) = s.strip_prefix("https://") else {
        return false;
    };
    let (host, port) = match rest.split_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (rest, None),
    };
    let label_ok = |l: &str| {
        let b = l.as_bytes();
        !b.is_empty()
            && b.len() <= 63
            && b[0] != b'-'
            && b[b.len() - 1] != b'-'
            && b.iter()
                .all(|&c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
    };
    let port_ok = |p: &str| {
        !p.is_empty()
            && p.len() <= 5
            && !p.starts_with('0')
            && p.bytes().all(|c| c.is_ascii_digit())
            && p.parse::<u32>().is_ok_and(|n| (1..=65535).contains(&n))
    };
    host.len() <= 253 && host.split('.').all(label_ok) && port.is_none_or(port_ok)
}

/// The option keys an html folder's widget may declare origins with in its
/// macro, and the directive each one feeds. Values are origins separated by
/// spaces.
pub const ORIGIN_OPTIONS: [&str; 2] = ["framedomains", "resourcedomains"];

/// One origin option's value checked and in canonical form: sorted,
/// deduplicated, space separated.
pub(crate) fn canonical_origins(key: &str, value: &str) -> Result<String, String> {
    let mut list: Vec<&str> = value.split_whitespace().collect();
    if list.is_empty() {
        return Err(format!("{key}= names no origin"));
    }
    for o in &list {
        if !origin_ok(o) {
            return Err(format!(
                "{key}= names `{o}`; only https origins (lowercase host and optional port) are allowed"
            ));
        }
    }
    list.sort_unstable();
    list.dedup();
    if list.len() > MAX_ORIGINS {
        return Err(format!(
            "{key}= names {} origins; at most {MAX_ORIGINS}",
            list.len()
        ));
    }
    Ok(list.join(" "))
}

/// The origins a widget's macro options declare (already canonical: the
/// widget list checked them).
pub(crate) fn option_origins(options: &[WidgetOption]) -> WidgetCsp {
    let list = |key: &str| -> Vec<String> {
        options
            .iter()
            .filter(|o| o.key == key)
            .flat_map(|o| o.value.split_whitespace().map(str::to_string))
            .collect()
    };
    WidgetCsp {
        connect_domains: Vec::new(),
        resource_domains: list("resourcedomains"),
        frame_domains: list("framedomains"),
    }
}

/// The origins `who` declares (an html folder's `widget.json` and its
/// widgets' macro options, or a package's manifest): every origin checked again, each directive
/// sorted and deduplicated, and at most [`MAX_ORIGINS`] in all. The one
/// check every declaration passes, for the widget list, the approval
/// snapshot and `runtime.json` alike.
pub(crate) fn declared_origins(
    who: &str,
    manifest: &WidgetCsp,
    options: &WidgetCsp,
) -> Result<WidgetCsp, String> {
    let join = |a: &Vec<String>, b: &Vec<String>| {
        let mut v: Vec<String> = a.iter().chain(b).cloned().collect();
        v.sort();
        v.dedup();
        v
    };
    let out = WidgetCsp {
        connect_domains: join(&manifest.connect_domains, &options.connect_domains),
        resource_domains: join(&manifest.resource_domains, &options.resource_domains),
        frame_domains: join(&manifest.frame_domains, &options.frame_domains),
    };
    let all: Vec<&String> = out
        .connect_domains
        .iter()
        .chain(&out.resource_domains)
        .chain(&out.frame_domains)
        .collect();
    if let Some(bad) = all.iter().find(|o| !origin_ok(o)) {
        return Err(format!(
            "{who}: declares `{bad}`; only https origins (lowercase host and optional port) are allowed"
        ));
    }
    if all.len() > MAX_ORIGINS {
        return Err(format!(
            "{who}: declares {} origins; at most {MAX_ORIGINS}",
            all.len()
        ));
    }
    Ok(out)
}

/// The `csp` of an html folder: `widget.json` beside its `index.html`, if
/// there is one. The folder must exist and sit inside the
/// project; a manifest that does not parse, or names anything but `https`
/// origins, fails the whole call (an origin lands in a response header).
pub(crate) fn bundle_csp(
    cx: &Core,
    root_id: &str,
    main_dir_rel: &typed_path::Utf8UnixPath,
    id: &str,
    bundle: &str,
) -> Result<Option<WidgetCsp>, String> {
    let dir_rel = main_dir_rel.join(bundle);
    let dir = crate::fs::resolve_in(cx, root_id, dir_rel.as_str())
        .map_err(|e| format!("widget {id}: html folder {bundle}: {e}"))?;
    let manifest = dir.join(BUNDLE_MANIFEST);
    if std::fs::symlink_metadata(&manifest).is_err() {
        return Ok(None);
    }
    let rel = dir_rel.join(BUNDLE_MANIFEST);
    let path = crate::fs::resolve_in(cx, root_id, rel.as_str())
        .map_err(|e| format!("widget {id}: {BUNDLE_MANIFEST}: {e}"))?;
    use std::io::Read as _;
    let cant = |e: std::io::Error| format!("widget {id}: cannot read {BUNDLE_MANIFEST}: {e}");
    let mut bytes = Vec::new();
    std::fs::File::open(&path)
        .map_err(cant)?
        .take(MAX_MANIFEST_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(cant)?;
    if bytes.len() > MAX_MANIFEST_BYTES {
        return Err(too_big(id));
    }
    let text = String::from_utf8(bytes)
        .map_err(|_| format!("widget {id}: {BUNDLE_MANIFEST} is not UTF-8"))?;
    manifest_csp(id, &text)
}

fn too_big(id: &str) -> String {
    format!(
        "widget {id}: {BUNDLE_MANIFEST} is larger than {} KiB",
        MAX_MANIFEST_BYTES / 1024
    )
}

/// The `csp` an html folder's `widget.json` text declares, validated: one
/// parser for the widget list and the approval digest. Text over
/// [`MAX_MANIFEST_BYTES`] is refused before it is parsed.
pub(crate) fn manifest_csp(id: &str, text: &str) -> Result<Option<WidgetCsp>, String> {
    if text.len() > MAX_MANIFEST_BYTES {
        return Err(too_big(id));
    }
    let json: serde_json::Value = serde_json::from_str(text)
        .map_err(|e| format!("widget {id}: {BUNDLE_MANIFEST} is not valid JSON: {e}"))?;
    let Some(csp) = json.get("csp") else {
        return Ok(None);
    };
    let csp: WidgetCsp = serde_json::from_value(csp.clone())
        .map_err(|e| format!("widget {id}: {BUNDLE_MANIFEST} csp: {e}"))?;
    for origin in csp
        .connect_domains
        .iter()
        .chain(&csp.resource_domains)
        .chain(&csp.frame_domains)
    {
        if !origin_ok(origin) {
            return Err(format!(
                "widget {id}: {BUNDLE_MANIFEST} declares `{origin}`; only https origins (lowercase host and optional port) are allowed"
            ));
        }
    }
    let csp = declared_origins(&format!("widget {id}"), &csp, &WidgetCsp::default())
        .map_err(|e| format!("{e} ({BUNDLE_MANIFEST})"))?;
    Ok((!csp.is_empty()).then_some(csp))
}
