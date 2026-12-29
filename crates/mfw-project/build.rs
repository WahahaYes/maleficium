use std::error::Error;
use std::path::PathBuf;

type BuildResult<T = ()> = Result<T, Box<dyn Error>>;

/// `$<name>` as a path.
fn env_path(name: &str) -> BuildResult<PathBuf> {
    Ok(PathBuf::from(
        std::env::var(name).map_err(|e| format!("{name}: {e}"))?,
    ))
}

/// Passes `pins.toml`'s `[tex]` table to `env!`: `MFW_TEX_URL` and
/// `MFW_TEX_SHA256`, and the sizes `MFW_TEX_DOWNLOAD` and `MFW_TEX_INSTALLED`.
fn pin_tex() -> BuildResult {
    let path = env_path("CARGO_MANIFEST_DIR")?.join("../../pins.toml");
    println!("cargo:rerun-if-changed={}", path.display());
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let table: Vec<(&str, &str)> = text
        .lines()
        .map(str::trim)
        .skip_while(|l| *l != "[tex]")
        .skip(1)
        .take_while(|l| !l.starts_with('['))
        .filter_map(|l| l.split_once('='))
        .map(|(key, value)| (key.trim(), value.trim()))
        .collect();
    for key in ["url", "sha256", "download", "installed"] {
        let value = table.iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
        let value = match key {
            "url" => value.and_then(quoted),
            "sha256" => value
                .and_then(quoted)
                .filter(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit())),
            _ => value.filter(|v| v.parse::<u64>().is_ok() && !v.starts_with('+')),
        };
        let value = value.ok_or_else(|| format!("{}: no valid [tex] {key}", path.display()))?;
        println!("cargo:rustc-env=MFW_TEX_{}={value}", key.to_uppercase());
    }
    Ok(())
}

/// The text of one non-empty quoted string.
fn quoted(value: &str) -> Option<&str> {
    let text = value.strip_prefix('"')?.strip_suffix('"')?;
    (!text.is_empty() && !text.contains('"')).then_some(text)
}

fn main() -> BuildResult {
    pin_tex()
}
