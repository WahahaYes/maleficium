//! The paper's theme: the token values the reader page, its chrome and the
//! widgets all take, from one record. `maleficium-interactive.sty` defines
//! the token set with the house values, follows the document's page colour
//! and fonts, and writes the result into the `<jobname>.mfw` sidecar as
//! `theme|<mode>|<token>|<value>` lines ([`Lines`] reads them). The
//! exporter renders the page's CSS from it ([`Theme::css`]), the reader
//! hands the same values to every widget in its `init` and `theme`
//! messages ([`Theme::json`]), and the poster renderer gives a widget the
//! light set ([`Theme::tokens`]). A paper without the package has no record
//! and reads in [`Theme::house`].
//!
//! Token values land in CSS, so every value is checked for anything that
//! could break out of its declaration ([`value_ok`]) when the record is
//! read, and again when CSS is written. Names outside [`TOKENS`] are
//! refused.

use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// One token of the set: its name, the house light value, and the house
/// dark value when the token changes with the mode.
#[derive(Debug, Clone, Copy)]
pub struct Token {
    pub name: &'static str,
    pub light: &'static str,
    pub dark: Option<&'static str>,
}

const fn shared(name: &'static str, v: &'static str) -> Token {
    Token {
        name,
        light: v,
        dark: None,
    }
}

const fn moded(name: &'static str, l: &'static str, d: &'static str) -> Token {
    Token {
        name,
        light: l,
        dark: Some(d),
    }
}

/// Every token, in the order the package writes them, with the house
/// values: what the package records for a document in the house fonts on a
/// white page (pinned against a compiled record in the tests).
pub const TOKENS: &[Token] = &[
    shared("--m-font-body", "\"Libertinus Serif\", Georgia, serif"),
    shared(
        "--m-font-heading",
        "\"Libertinus Sans\", system-ui, sans-serif",
    ),
    shared(
        "--m-font-mono",
        "\"Libertinus Mono\", ui-monospace, monospace",
    ),
    shared("--m-font-math", "\"Libertinus Math\", math"),
    shared("--m-size-base", "1.0625rem"),
    shared("--m-scale", "1.2"),
    shared("--m-size-small", "0.875em"),
    shared("--m-leading", "1.6"),
    shared("--m-measure", "68ch"),
    shared("--m-figure-max", "min(100%, 64rem)"),
    shared("--m-space-1", "0.25rem"),
    shared("--m-space-2", "0.5rem"),
    shared("--m-space-3", "1rem"),
    shared("--m-space-4", "1.5rem"),
    shared("--m-space-5", "2.5rem"),
    shared("--m-space-6", "4rem"),
    shared("--m-radius", "6px"),
    moded("--m-color-bg", "#FBFAF7", "#16181D"),
    moded("--m-color-surface", "#F1EFE9", "#1F2229"),
    moded("--m-color-text", "#1E1B24", "#DFE1E6"),
    moded("--m-color-muted", "#6B6676", "#9AA1AD"),
    moded("--m-color-rule", "#D9D5E0", "#343944"),
    moded("--m-color-link", "#5B2A86", "#B79AD4"),
    moded("--m-color-accent", "#5B2A86", "#B79AD4"),
    moded("--m-color-target", "#FFF4C2", "#3A3420"),
    moded("--m-color-error", "#B3261E", "#FF8A80"),
    moded("--m-color-error-bg", "#FDECEA", "#3A2220"),
    moded("--m-color-warning", "#8A5A00", "#F0B73C"),
    moded("--m-tooltip-bg", "#FFFFFF", "#262A32"),
    moded("--m-tooltip-fg", "#1E1B24", "#DFE1E6"),
    moded("--m-tooltip-border", "#D9D5E0", "#434957"),
    moded(
        "--m-shadow",
        "0 2px 8px rgba(30, 27, 36, 0.16)",
        "0 2px 10px rgba(0, 0, 0, 0.5)",
    ),
    moded("--m-figure-bg", "#FFFFFF", "#1C1F25"),
    moded("--m-figure-surface", "#F0F0F0", "#2A2C32"),
    moded("--m-figure-ink", "#1E1B24", "#DFE1E6"),
    moded("--m-figure-accent", "#5B2A86", "#B79AD4"),
    moded("--m-cat-1", "#2A78D6", "#3987E5"),
    moded("--m-cat-2", "#EB6834", "#D95926"),
    moded("--m-cat-3", "#1BAF7A", "#199E70"),
    moded("--m-cat-4", "#EDA100", "#C98500"),
    moded("--m-cat-5", "#E87BA4", "#D55181"),
    moded("--m-cat-6", "#008300", "#008300"),
    moded("--m-cat-7", "#4A3AA7", "#9085E9"),
    moded("--m-cat-8", "#E34948", "#E66767"),
    moded("--m-seq-1", "#CDE2FB", "#0D366B"),
    moded("--m-seq-2", "#86B6EF", "#1C5CAB"),
    moded("--m-seq-3", "#3987E5", "#3987E5"),
    moded("--m-seq-4", "#1C5CAB", "#86B6EF"),
    moded("--m-seq-5", "#0D366B", "#CDE2FB"),
    moded("--m-div-low", "#256ABF", "#3987E5"),
    moded("--m-div-mid", "#F0EFEC", "#383835"),
    moded("--m-div-high", "#E34948", "#E66767"),
];

fn token(name: &str) -> Option<&'static Token> {
    TOKENS.iter().find(|t| t.name == name)
}

/// Whether `v` cannot break out of its declaration: it is not blank, has
/// no `;`, brace, `<`, backslash, newline, `url(`, `/*` or `*/`, and its
/// strings, parentheses and brackets all close.
pub fn value_ok(v: &str) -> bool {
    !v.trim_matches(|c: char| c.is_ascii_whitespace()).is_empty()
        && !v.contains([';', '{', '}', '<', '\\', '\n', '\r', '\x0c'])
        && !v.contains("/*")
        && !v.contains("*/")
        && !v.to_ascii_lowercase().contains("url(")
        && balanced(v)
}

/// Whether every `"` or `'` string in `v` is closed by its own quote, and
/// every `(` and `[` outside strings by its own `)` or `]`, in order.
fn balanced(v: &str) -> bool {
    let mut quote = None;
    let mut closers = Vec::new();
    for c in v.chars() {
        match (quote, c) {
            (Some(q), _) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(') => closers.push(')'),
            (None, '[') => closers.push(']'),
            (None, ')' | ']') if closers.pop() != Some(c) => return false,
            (None, _) => {}
        }
    }
    quote.is_none() && closers.is_empty()
}

/// Whether `value` may be the value of token `name`; `Err` says why not,
/// for a warning.
pub fn check(name: &str, value: &str) -> Result<(), String> {
    token(name).ok_or_else(|| format!("{name} is not a theme token"))?;
    if value_ok(value) {
        Ok(())
    } else {
        Err(format!(
            "{name}: `{value}` could break out of its declaration"
        ))
    }
}

/// Every token's value in both modes. Built only from checked values:
/// [`Theme::house`], or a record read by [`Lines`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Theme {
    light: BTreeMap<String, String>,
    dark: BTreeMap<String, String>,
    /// The author's reader stylesheet (`\maleficiumreaderstyle`), relative
    /// to the main file's folder; read and checked by the exporter
    /// ([`crate::reader_style`]), never trusted from here.
    pub style: Option<String>,
}

/// The two colour modes.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
    ts_rs::TS,
)]
#[serde(rename_all = "lowercase")]
#[schemars(rename = "ColorMode")]
#[ts(rename = "ColorMode")]
pub enum Mode {
    Light,
    Dark,
}

impl Theme {
    /// The house values, for a paper with no theme record.
    pub fn house() -> Self {
        let light: BTreeMap<String, String> = TOKENS
            .iter()
            .map(|t| (t.name.to_string(), t.light.to_string()))
            .collect();
        let dark = TOKENS
            .iter()
            .map(|t| (t.name.to_string(), t.dark.unwrap_or(t.light).to_string()))
            .collect();
        Self {
            light,
            dark,
            style: None,
        }
    }

    /// The theme one widget gets with its own plate (`plate=` on the widget):
    /// `plate` behind it in both modes, a surface stepped from it, and the
    /// ink, accent and data colours of whichever mode reads on it (dark when
    /// its gray is under 0.45, the package's own threshold). `plate` is
    /// `#rrggbb`.
    pub fn with_plate(&self, plate: &str) -> Result<Theme, String> {
        let rgb = hex_rgb(plate).ok_or_else(|| format!("plate `{plate}` is not #rrggbb"))?;
        let dark = plate_mode(plate) == Some(Mode::Dark);
        let mut tokens = self
            .tokens(if dark { Mode::Dark } else { Mode::Light })
            .clone();
        let toward = if dark { 255.0 } else { 0.0 };
        let surface: Vec<f64> = rgb.iter().map(|c| c * 0.94 + toward * 0.06).collect();
        tokens.insert("--m-figure-bg".into(), plate.to_ascii_uppercase());
        tokens.insert("--m-figure-surface".into(), rgb_hex(&surface));
        Ok(Theme {
            light: tokens.clone(),
            dark: tokens,
            style: None,
        })
    }

    /// The theme with a reader stylesheet's token declarations on top, as
    /// the page's cascade resolves them: a `.m-reader` value is the light
    /// one, and the dark one too for a token that does not change with the
    /// mode; a `[data-theme=dark]` value is the dark one, whatever the
    /// order. Values come checked from [`crate::reader_style::tokens`].
    pub fn restyled(&self, s: &crate::reader_style::StyleTokens) -> Theme {
        let mut t = self.clone();
        for (k, v) in &s.light {
            t.light.insert(k.clone(), v.clone());
            if token(k).is_some_and(|t| t.dark.is_none()) {
                t.dark.insert(k.clone(), v.clone());
            }
        }
        for (k, v) in &s.dark {
            t.dark.insert(k.clone(), v.clone());
        }
        t
    }

    /// Every token's value in `mode`.
    pub fn tokens(&self, mode: Mode) -> &BTreeMap<String, String> {
        match mode {
            Mode::Light => &self.light,
            Mode::Dark => &self.dark,
        }
    }

    /// `{light: {token: value}, dark: {...}}`: what the reader page hands
    /// its widgets.
    pub fn json(&self) -> Value {
        let map = |m: &BTreeMap<String, String>| {
            Value::Object(
                m.iter()
                    .map(|(k, v)| (k.clone(), Value::from(v.as_str())))
                    .collect::<Map<_, _>>(),
            )
        };
        serde_json::json!({ "light": map(&self.light), "dark": map(&self.dark) })
    }

    /// The page's token CSS: every token on `.m-reader`, the ones that
    /// change in dark mode again under `[data-theme="dark"]`, and
    /// `--m-paper`, the light plate the page's own pictures (graphics and
    /// widget posters) keep in both modes. Every value is checked again
    /// here; one that fails is an error, never written.
    pub fn css(&self) -> Result<String, String> {
        let decls = |m: &BTreeMap<String, String>, only_moded: bool| -> Result<String, String> {
            let mut out = String::new();
            for t in TOKENS {
                if only_moded && t.dark.is_none() {
                    continue;
                }
                let v = m
                    .get(t.name)
                    .ok_or_else(|| format!("the theme has no value for {}", t.name))?;
                if !value_ok(v) {
                    return Err(format!(
                        "the theme's value for {} could break out of its declaration",
                        t.name
                    ));
                }
                out.push_str(&format!("{}:{v};", t.name));
            }
            Ok(out)
        };
        let paper = &self.light["--m-figure-bg"];
        Ok(format!(
            ".m-reader{{{}--m-paper:{paper}}}\n.m-reader[data-theme=\"dark\"]{{{}}}\n",
            decls(&self.light, false)?,
            decls(&self.dark, true)?.trim_end_matches(';'),
        ))
    }
}

/// The theme lines of one sidecar, gathered as they are read. Light lines
/// must give every token once; dark lines every token that changes with
/// the mode, once, and nothing else.
#[derive(Debug, Default)]
pub struct Lines {
    light: BTreeMap<String, String>,
    dark: BTreeMap<String, String>,
}

impl Lines {
    /// One `theme|<mode>|<token>|<value>` line, split into its fields after
    /// the tag. `n` is its line number, for the error.
    pub fn add(&mut self, n: usize, fields: &[&str]) -> Result<(), String> {
        let [mode, name, value] = fields else {
            return Err(format!(
                "widget sidecar line {n}: a theme line has {} fields, expected 4",
                fields.len() + 1
            ));
        };
        let t = token(name)
            .ok_or_else(|| format!("widget sidecar line {n}: unknown theme token `{name}`"))?;
        let map = match *mode {
            "light" => &mut self.light,
            "dark" if t.dark.is_some() => &mut self.dark,
            "dark" => return Err(format!("widget sidecar line {n}: {name} has no dark value")),
            _ => {
                return Err(format!(
                    "widget sidecar line {n}: unknown theme mode `{mode}`"
                ));
            }
        };
        if !value_ok(value) {
            return Err(format!(
                "widget sidecar line {n}: the value of {name} could break out of its declaration"
            ));
        }
        if map.insert(name.to_string(), value.to_string()).is_some() {
            return Err(format!(
                "widget sidecar line {n}: {name} is given twice for {mode}"
            ));
        }
        Ok(())
    }

    /// The theme, or None when the sidecar had no theme lines.
    pub fn finish(self) -> Result<Option<Theme>, String> {
        if self.light.is_empty() && self.dark.is_empty() {
            return Ok(None);
        }
        let missing: Vec<&str> = TOKENS
            .iter()
            .filter(|t| {
                !self.light.contains_key(t.name)
                    || (t.dark.is_some() && !self.dark.contains_key(t.name))
            })
            .map(|t| t.name)
            .collect();
        if !missing.is_empty() {
            return Err(format!(
                "the widget sidecar's theme lacks {}; recompile the document",
                missing.join(", ")
            ));
        }
        let mut dark = self.light.clone();
        dark.extend(self.dark);
        Ok(Some(Theme {
            light: self.light,
            dark,
            style: None,
        }))
    }
}

/// The mode whose ink reads on `plate` (`#rrggbb`): dark when its gray is
/// under 0.45, the package's own threshold.
pub fn plate_mode(plate: &str) -> Option<Mode> {
    let c = hex_rgb(plate)?;
    let gray = 0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2];
    Some(if gray < 0.45 * 255.0 {
        Mode::Dark
    } else {
        Mode::Light
    })
}

/// `#rrggbb` as three channels, 0 to 255.
fn hex_rgb(v: &str) -> Option<[f64; 3]> {
    let h = v.strip_prefix('#')?;
    if h.len() != 6 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let ch = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok().map(f64::from);
    Some([ch(0)?, ch(2)?, ch(4)?])
}

fn rgb_hex(c: &[f64]) -> String {
    // necro-allow rust/lossy-cast: clamped to 0..=255 on this line (NaN casts to 0)
    let b = |v: f64| v.round().clamp(0.0, 255.0) as u8;
    format!("#{:02X}{:02X}{:02X}", b(c[0]), b(c[1]), b(c[2]))
}

#[cfg(test)]
mod tests;
