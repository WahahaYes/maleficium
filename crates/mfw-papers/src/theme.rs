//! The paper's theme: the token values the reader page and its chrome
//! take, from one record. `maleficium-interactive.sty` defines the token set
//! with the house values, follows the document's page colour and fonts, and
//! writes the result into the `<jobname>.mfw` sidecar as
//! `theme|<mode>|<token>|<value>` lines ([`Lines`] reads them). The exporter
//! renders the page's CSS from it ([`Theme::css`]). The reader sends each
//! widget the values the page computes for [`widget_tokens`], in a `theme`
//! message. A paper without the package has no record and reads in
//! [`Theme::house`].
//!
//! Token values land in CSS, so every value is checked for anything that
//! could break out of its declaration ([`value_ok`]) when the record is
//! read, and again when CSS is written. Names outside [`TOKENS`] are
//! refused.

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
    shared("--m-paper", "#FFFFFF"),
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
];

fn token(name: &str) -> Option<&'static Token> {
    TOKENS.iter().find(|t| t.name == name)
}

/// The tokens a widget gets: the colours, the fonts, the base size and the
/// corner radius.
pub fn widget_tokens() -> Vec<&'static str> {
    TOKENS
        .iter()
        .map(|t| t.name)
        .filter(|n| {
            n.starts_with("--m-color-")
                || n.starts_with("--m-font-")
                || matches!(*n, "--m-size-base" | "--m-radius")
        })
        .collect()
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

/// Every token's light value, and the dark one of each token that changes
/// with the mode. Built only from checked values:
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

impl Theme {
    /// The house values, for a paper with no theme record.
    pub fn house() -> Self {
        let light = TOKENS
            .iter()
            .map(|t| (t.name.to_string(), t.light.to_string()))
            .collect();
        let dark = TOKENS
            .iter()
            .filter_map(|t| Some((t.name.to_string(), t.dark?.to_string())))
            .collect();
        Self {
            light,
            dark,
            style: None,
        }
    }

    /// The page's token CSS: every token on `.m-reader`, and the ones that
    /// change in dark mode again under `[data-theme="dark"]`. Every value is
    /// checked again here; one that fails is an error, never written.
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
        Ok(format!(
            ".m-reader{{{}}}\n.m-reader[data-theme=\"dark\"]{{{}}}\n",
            decls(&self.light, false)?.trim_end_matches(';'),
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
        Ok(Some(Theme {
            light: self.light,
            dark: self.dark,
            style: None,
        }))
    }
}

#[cfg(test)]
mod tests;
