use std::error::Error;
use std::path::Path;

/// Passes `pins.toml`'s `[bundle]` url and digest to `env!` as
/// `MFW_BUNDLE_URL` and `MFW_BUNDLE_DIGEST`.
fn main() -> Result<(), Box<dyn Error>> {
    let path = Path::new(&std::env::var("CARGO_MANIFEST_DIR")?).join("../../pins.toml");
    println!("cargo:rerun-if-changed={}", path.display());
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut section = "";
    let mut found = Vec::new();
    for (n, line) in text.lines().map(str::trim).enumerate() {
        if line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name;
        } else if let Some((key, value)) = line.split_once('=') {
            let key = key.trim();
            if section == "bundle" && matches!(key, "url" | "digest") {
                // One non-empty "string", then only whitespace or a # comment.
                let value = value
                    .trim_start()
                    .strip_prefix('"')
                    .and_then(|v| v.split_once('"'))
                    .filter(|(v, rest)| {
                        !v.is_empty() && matches!(rest.trim().chars().next(), None | Some('#'))
                    })
                    .map(|(v, _)| v)
                    .ok_or_else(|| {
                        format!(
                            "{}:{}: {key} wants one non-empty quoted string",
                            path.display(),
                            n + 1
                        )
                    })?;
                println!("cargo:rustc-env=MFW_BUNDLE_{}={value}", key.to_uppercase());
                found.push(key);
            }
        }
    }
    match ["url", "digest"].into_iter().find(|k| !found.contains(k)) {
        Some(k) => Err(format!("{}: no [bundle] {k}", path.display()).into()),
        None => Ok(()),
    }
}
