//! Custom widget runtimes: the package an author installs under
//! `<project>/runtimes/<name>@<major>/`, its `runtime.json`, the checks a
//! package passes, and the binding of one widget's sidecar record to the
//! runtime it names.
//!
//! [`snapshot_runtime`] reads a package folder once and checks it
//! ([`check_package`]); the exporter folds those files and binds each
//! widget with [`bind`] against their manifest.

pub mod layer;
pub use layer::layered;

use crate::Core;
use crate::widgets::{Widget, WidgetSource};

use maleficium_structure::patterns;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest as _, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use typed_path::Utf8UnixPathBuf;

/// The project folder that holds installed runtimes.
pub const RUNTIMES_DIR: &str = "runtimes";
/// A package's manifest, at the top of its folder.
pub const MANIFEST: &str = "runtime.json";
/// The sidecar role the macro's mandatory argument is recorded under; bind
/// maps it to the runtime's primary role.
pub const PRIMARY: &str = "primary";
/// The kit a manifest may pin: `m-kit@<major>`, this major only.
pub const KIT_NAME: &str = "m-kit";
pub const KIT_MAJOR: u32 = 1;
/// The modules of the kit: one file each under `embed-runtime/src/kit/`.
pub const KIT_MODULES: &[&str] = &[
    "controls", "scales", "axes", "legend", "tooltip", "layout", "chart", "table", "scene3d",
    "plotly",
];
/// Option keys no runtime may declare: `\interactiveruntime`'s own
/// arguments and the sidecar's `sources` and `primary`. Every other key
/// belongs to the runtime that declares it.
pub const MACRO_KEYS: [&str; 10] = [
    "runtime", "poster", "height", "width", "id", "alt", "sources", "primary", "inline", "plate",
];
/// Option keys the macro records for the exporter (a remote role's url and
/// digest): no runtime may declare them either.
pub const EXPORT_KEYS: [&str; 2] = ["remote", "sha256"];

/// Whether no runtime may declare `k` as an option, param or selection.
fn reserved_key(k: &str) -> bool {
    MACRO_KEYS.contains(&k) || EXPORT_KEYS.contains(&k)
}

const SAMPLES_DIR: &str = "samples/";

/// Metadata every package may carry, whatever its manifest says: the
/// manifest, the top-level readme and licence, and the samples. Never folded
/// into the widget.
pub fn is_package_metadata(path: &str) -> bool {
    matches!(path, MANIFEST | "README.md" | "LICENSE") || path.starts_with(SAMPLES_DIR)
}

/// A name a package may not take: a built-in's, `html` or `custom`.
pub fn reserved_name(n: &str) -> bool {
    matches!(n, "html" | "custom") || crate::builtins::by_name(n).is_some()
}

/// A runtime name: the name pattern, not reserved.
pub fn valid_name(n: &str) -> bool {
    patterns::RUNTIME_NAME.is_match(n) && !reserved_name(n)
}

/// `<name>@<major>` with a valid name and a major of 1 to 9999.
pub fn valid_ref(r: &str) -> bool {
    split_ref(r).is_some()
}

/// The name and major of a valid ref.
pub fn split_ref(r: &str) -> Option<(&str, u32)> {
    split_any_ref(r).filter(|(name, _)| valid_name(name))
}

/// [`split_ref`] without the reserved-name rule: a built-in's ref passes.
fn split_any_ref(r: &str) -> Option<(&str, u32)> {
    let c = patterns::RUNTIME_REF.captures(r)?;
    Some((c.get(1)?.as_str(), c.get(2)?.as_str().parse().ok()?))
}

/// A source role name: plain, and not the sidecar's reserved `primary`.
pub fn valid_role(r: &str) -> bool {
    patterns::RUNTIME_ROLE.is_match(r) && r != PRIMARY
}

/// An option key's shape (the reserved keys are refused by the manifest).
pub fn valid_option_key(k: &str) -> bool {
    patterns::RUNTIME_KEY.is_match(k)
}

/// A relative path inside a package: plain segments, never `.` or `..`.
pub fn valid_path(p: &str) -> bool {
    patterns::PACKAGE_PATH.is_match(p) && p.split('/').all(|s| s != "." && s != "..")
}

// ---- runtime.json -----------------------------------------------------------

/// One source role a runtime accepts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SourceRole {
    #[serde(default)]
    pub primary: bool,
    pub required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The role may be given more than once.
    #[serde(default, skip_serializing_if = "is_false")]
    pub repeat: bool,
    /// A `remote=` https URL with its `sha256=` may stand in for the local
    /// file (a built-in's macro records them).
    #[serde(default, skip_serializing_if = "is_false")]
    pub remote: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS,
)]
#[serde(rename_all = "lowercase")]
pub enum OptionType {
    String,
    Number,
    Integer,
    Boolean,
}

impl OptionType {
    fn name(self) -> &'static str {
        match self {
            Self::String => "a string",
            Self::Number => "a number",
            Self::Integer => "an integer",
            Self::Boolean => "a boolean",
        }
    }
}

/// The canonical form an option's value is checked and rewritten to
/// ([`crate::widgets::params`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum OptionFormat {
    Camera,
    Size,
    Background,
    Scale,
    /// A moment of the source media, in seconds.
    Time,
}

impl OptionFormat {
    fn kind_word(self) -> &'static str {
        match self {
            Self::Camera => "camera",
            Self::Size => "size",
            Self::Background => "background",
            Self::Scale => "scale",
            Self::Time => "time",
        }
    }

    /// The value type a format's canonical form has.
    fn kind(self) -> OptionType {
        match self {
            Self::Scale | Self::Time => OptionType::Number,
            Self::Camera | Self::Size | Self::Background => OptionType::String,
        }
    }
}

/// The poster a runtime declares: read and checked, with no effect.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum PosterStrategy {
    #[default]
    Render,
    Crop,
    Author,
}

/// One option a runtime declares.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OptionSpec {
    #[serde(rename = "type")]
    pub kind: OptionType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, rename = "enum", skip_serializing_if = "Option::is_none")]
    pub choices: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minimum: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maximum: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_length: Option<usize>,
    /// The value's canonical form.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<OptionFormat>,
    /// For the PDF only (the LaTeX package and the exporter
    /// read it), never the runtime.
    #[serde(default, skip_serializing_if = "is_false")]
    pub pdf: bool,
}

/// The `options` object: a closed JSON-Schema-shaped object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OptionsSchema {
    #[serde(rename = "type")]
    pub kind: String,
    pub additional_properties: bool,
    pub properties: BTreeMap<String, OptionSpec>,
}

#[derive(
    Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS,
)]
#[serde(deny_unknown_fields)]
pub struct Capabilities {
    /// The video players the runtime may ask the reader to frame over it
    /// (the bridge's `play`): a widget frame has no origin, so a player
    /// can only be made by the reader page.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub players: Vec<Player>,
}

/// A video provider whose player the reader frames for a runtime that
/// declares it.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
    ts_rs::TS,
)]
#[serde(rename_all = "lowercase")]
pub enum Player {
    Youtube,
    Vimeo,
}

impl Player {
    /// The name a manifest and the bridge use.
    pub fn name(self) -> &'static str {
        match self {
            Self::Youtube => "youtube",
            Self::Vimeo => "vimeo",
        }
    }

    /// The origin the reader frames and the page's `frame-src` names.
    pub fn origin(self) -> &'static str {
        match self {
            Self::Youtube => "https://www.youtube-nocookie.com",
            Self::Vimeo => "https://player.vimeo.com",
        }
    }
}

/// The kit a runtime runs on, one pin for every module it lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Kit {
    /// `m-kit@<major>`.
    pub version: String,
    /// The modules spliced into the widget (each once, however often
    /// listed).
    pub modules: Vec<String>,
}

/// A value the widget draws its own control for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ParamSpec {
    #[serde(rename = "type")]
    pub kind: OptionType,
    pub default: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, rename = "enum", skip_serializing_if = "Option::is_none")]
    pub choices: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minimum: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maximum: Option<f64>,
    /// A number or integer param's control step, above 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_length: Option<usize>,
}

impl ParamSpec {
    /// The same value rules as an option with these fields.
    fn as_option(&self) -> OptionSpec {
        OptionSpec {
            kind: self.kind,
            default: Some(self.default.clone()),
            description: self.description.clone(),
            choices: self.choices.clone(),
            minimum: self.minimum,
            maximum: self.maximum,
            max_length: self.max_length,
            format: None,
            pdf: false,
        }
    }
}

/// What a selection holds. `keys` is a set of data keys
/// (strings or numbers), `interval` one numeric range `[low, high]`.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS,
)]
#[serde(rename_all = "camelCase")]
pub enum SelectionKind {
    Keys,
    Interval,
}

/// A selection the widget's own controls make (a brush, a picked set of
/// points).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SelectionSpec {
    pub kind: SelectionKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// A checked `runtime.json`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeManifest {
    pub name: String,
    /// Free text: the folder's `<name>@<major>` is the identity.
    pub version: String,
    pub title: String,
    pub description: String,
    pub authors: Vec<String>,
    /// The licence the package names, for attribution: free text, empty
    /// when it names none.
    pub license: String,
    pub sources: BTreeMap<String, SourceRole>,
    pub options: Option<OptionsSchema>,
    pub capabilities: Capabilities,
    #[serde(skip_serializing_if = "is_default_poster")]
    pub poster: PosterStrategy,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kit: Option<Kit>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, ParamSpec>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub selections: BTreeMap<String, SelectionSpec>,
    /// The built-in this package layers on (`chart@1`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extends: Option<String>,
}

fn is_default_poster(p: &PosterStrategy) -> bool {
    *p == PosterStrategy::Render
}

/// A package's `runtime.json` as written.
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schemars(title = "maleficium runtime.json")]
struct ManifestFile {
    name: String,
    version: String,
    title: String,
    description: String,
    authors: Vec<String>,
    #[serde(default)]
    license: String,
    sources: BTreeMap<String, SourceRole>,
    #[serde(default)]
    options: Option<OptionsSchema>,
    #[serde(default)]
    capabilities: Capabilities,
    #[serde(default)]
    poster: Option<PosterStrategy>,
    #[serde(default)]
    kit: Option<Kit>,
    #[serde(default)]
    params: BTreeMap<String, ParamSpec>,
    #[serde(default)]
    selections: BTreeMap<String, SelectionSpec>,
    #[serde(default)]
    extends: Option<String>,
}

/// Who wrote a manifest: a project's package (a layered one included,
/// [`layered`]) or this build (a built-in). Both are checked against the
/// same contract; a built-in takes a reserved name and extends nothing.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    Package,
    Builtin,
}

impl RuntimeManifest {
    /// The role the macro's mandatory argument fills: empty for a runtime
    /// that takes no sources.
    pub fn primary_role(&self) -> &str {
        self.sources
            .iter()
            .find(|(_, r)| r.primary)
            .map_or("", |(k, _)| k.as_str())
    }
}

/// `options.<k>`'s rules, the default included.
fn check_option(k: &str, o: &OptionSpec) -> Result<(), String> {
    let bad = |rule: &str| Err(format!("options.{k}: {rule}"));
    if let Some(f) = o.format.filter(|f| f.kind() != o.kind) {
        let applies = match f.kind() {
            OptionType::Number => "format applies to number options only",
            _ => "format applies to string options only",
        };
        return bad(applies);
    }
    let numeric = matches!(o.kind, OptionType::Number | OptionType::Integer);
    if o.choices.is_some() && o.kind != OptionType::String {
        return bad("enum applies to string options only");
    }
    if o.max_length.is_some() && o.kind != OptionType::String {
        return bad("maxLength applies to string options only");
    }
    if (o.minimum.is_some() || o.maximum.is_some()) && !numeric {
        return bad("minimum and maximum apply to number and integer options only");
    }
    if o.max_length == Some(0) {
        return bad("maxLength must be at least 1");
    }
    for v in [o.minimum, o.maximum].into_iter().flatten() {
        if !v.is_finite() || (o.kind == OptionType::Integer && v.fract() != 0.0) {
            return bad("minimum and maximum must be finite, and whole for an integer");
        }
    }
    if let (Some(lo), Some(hi)) = (o.minimum, o.maximum)
        && lo > hi
    {
        return bad("minimum is above maximum");
    }
    if let Some(c) = &o.choices {
        if c.is_empty() {
            return bad("enum lists no value");
        }
        let distinct: BTreeSet<&String> = c.iter().collect();
        if distinct.len() != c.len() {
            return bad("enum lists a value twice");
        }
        if let Some(v) = c.iter().find(|v| !string_ok(v)) {
            return Err(format!(
                "options.{k}: enum value `{v}` is not a value a document can write"
            ));
        }
    }
    if let Some(d) = &o.default {
        let raw = match d {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        check_value(k, o, d, &raw)
            .map_err(|e| format!("options.{k}: default does not validate: {e}"))?;
    }
    Ok(())
}

fn string_ok(s: &str) -> bool {
    patterns::STRING_VALUE.is_match(s) && !s.chars().any(char::is_control)
}

fn shown(v: f64) -> String {
    format!("{v}")
}

/// The type, range, enum and length rules on a typed value (the default,
/// or a converted sidecar value). Messages name the key and the value as
/// written (`raw`).
fn check_value(k: &str, o: &OptionSpec, v: &Value, raw: &str) -> Result<(), String> {
    let text = raw;
    match (o.kind, v) {
        (OptionType::String, Value::String(s)) => {
            if !string_ok(s) {
                return Err(format!("option {k}=`{s}` is not a string"));
            }
            if let Some(max) = o.max_length.filter(|max| s.chars().count() > *max) {
                return Err(format!("option {k} is longer than {max} characters"));
            }
            if let Some(c) = &o.choices
                && !c.iter().any(|x| x == s)
            {
                return Err(format!("option {k}={s} is not one of {}", c.join(", ")));
            }
        }
        (OptionType::Boolean, Value::Bool(_)) => {}
        (OptionType::Integer, Value::Number(n)) if n.is_i64() => {}
        (OptionType::Number, Value::Number(n)) if n.as_f64().is_some_and(f64::is_finite) => {}
        _ => return Err(format!("option {k}=`{text}` is not {}", o.kind.name())),
    }
    if let Some(x) = v.as_f64() {
        if let Some(lo) = o.minimum.filter(|lo| x < *lo) {
            return Err(format!("option {k}={text} is below {}", shown(lo)));
        }
        if let Some(hi) = o.maximum.filter(|hi| x > *hi) {
            return Err(format!("option {k}={text} is above {}", shown(hi)));
        }
    }
    Ok(())
}

/// A sidecar option value (a string the document wrote) as the typed JSON
/// value its declaration asks for, every rule checked.
fn convert(k: &str, o: &OptionSpec, raw: &str) -> Result<Value, String> {
    let not = || format!("option {k}=`{raw}` is not {}", o.kind.name());
    // A formatted option's rule is its canonicalizer, whose canonical form
    // may hold characters a plain string may not (a colour's `#`).
    if let Some(f) = o.format {
        let canonical = crate::widgets::params::canonical_format(f, k, raw)?;
        return match o.kind {
            OptionType::String => Ok(Value::String(canonical)),
            _ => canonical
                .parse::<f64>()
                .ok()
                .and_then(serde_json::Number::from_f64)
                .map(Value::Number)
                .ok_or_else(not),
        };
    }
    let v = match o.kind {
        OptionType::String => {
            if !string_ok(raw) {
                return Err(not());
            }
            Value::String(raw.to_string())
        }
        OptionType::Boolean => match raw {
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            _ => return Err(not()),
        },
        OptionType::Integer => {
            if !patterns::INTEGER_VALUE.is_match(raw) {
                return Err(not());
            }
            Value::from(raw.parse::<i64>().map_err(|_| not())?)
        }
        OptionType::Number => {
            if !patterns::NUMBER_VALUE.is_match(raw) {
                return Err(not());
            }
            let f: f64 = raw.parse().map_err(|_| not())?;
            Value::Number(serde_json::Number::from_f64(f).ok_or_else(not)?)
        }
    };
    check_value(k, o, &v, raw)?;
    Ok(v)
}

/// The JSON Schema of `runtime.json` as written.
#[cfg(test)]
pub(crate) fn file_schema() -> schemars::Schema {
    schemars::schema_for!(ManifestFile)
}

/// Parse and check one `runtime.json` of the package `reference`
/// (`<name>@<major>`, its folder name). Every message is prefixed
/// `runtime <ref>: `.
pub fn parse_manifest(reference: &str, text: &str) -> Result<RuntimeManifest, String> {
    parse_inner(reference, text, Origin::Package).map_err(|e| format!("runtime {reference}: {e}"))
}

/// Parse and check a built-in's embedded `runtime.json`: its name is a
/// reserved one.
pub(crate) fn parse_builtin(reference: &str, text: &str) -> Result<RuntimeManifest, String> {
    parse_inner(reference, text, Origin::Builtin)
        .map_err(|e| format!("built-in runtime {reference}: {e}"))
}

fn parse_inner(reference: &str, text: &str, origin: Origin) -> Result<RuntimeManifest, String> {
    let split = match origin {
        Origin::Package => split_ref(reference),
        Origin::Builtin => {
            split_any_ref(reference).filter(|(n, _)| patterns::RUNTIME_NAME.is_match(n))
        }
    };
    let (folder_name, _) = split.ok_or_else(|| format!("`{reference}` is not <name>@<major>"))?;
    let raw: Value =
        serde_json::from_str(text).map_err(|e| format!("{MANIFEST} is not valid JSON: {e}"))?;
    let f: ManifestFile = serde_json::from_value(raw).map_err(|e| format!("{MANIFEST}: {e}"))?;
    check_composable(&f, origin)?;
    if f.name != folder_name {
        return Err(format!("name `{}` does not match its folder", f.name));
    }
    if let Some(r) = f.sources.keys().find(|r| !valid_role(r)) {
        return Err(format!("sources: `{r}` is not a role name"));
    }
    let primaries: Vec<&String> = f
        .sources
        .iter()
        .filter(|(_, s)| s.primary)
        .map(|(k, _)| k)
        .collect();
    if !f.sources.is_empty() && primaries.len() != 1 {
        return Err(format!(
            "sources: exactly one role must be primary, found {}",
            primaries.len()
        ));
    }
    if let Some(p) = primaries.first() {
        if !f.sources[*p].required {
            return Err(format!("sources: the primary role {p} must be required"));
        }
        if f.sources[*p].repeat {
            return Err(format!("sources: the primary role {p} cannot repeat"));
        }
    }
    if let Some(o) = &f.options {
        if o.kind != "object" {
            return Err("options: type must be \"object\"".to_string());
        }
        if o.additional_properties {
            return Err("options: additionalProperties must be false".to_string());
        }
        for (k, spec) in &o.properties {
            if !valid_option_key(k) || reserved_key(k) {
                return Err(format!("options: `{k}` is not an allowed option name"));
            }
            // A vocabulary key has its one format; a manifest that states
            // none gets it.
            if let Some(f) = crate::widgets::params::vocabulary_format(k)
                && (spec.format.is_some_and(|g| g != f) || spec.kind != f.kind())
            {
                return Err(format!(
                    "options.{k}: `{k}` is the package's {} option",
                    f.kind_word()
                ));
            }
            check_option(k, spec)?;
        }
    }
    Ok(RuntimeManifest {
        name: f.name,
        version: f.version,
        title: f.title,
        description: f.description,
        authors: f.authors,
        license: f.license,
        sources: f.sources,
        options: f.options,
        capabilities: f.capabilities,
        poster: f.poster.unwrap_or_default(),
        kit: f.kit,
        params: f.params,
        selections: f.selections,
        extends: f.extends,
    })
}

/// `kit`, `params`, `selections` and `extends`, each well formed. A
/// param's name is an option key no option of this runtime uses.
fn check_composable(f: &ManifestFile, origin: Origin) -> Result<(), String> {
    if let Some(kit) = &f.kit {
        let major = split_any_ref(&kit.version)
            .filter(|(n, _)| *n == KIT_NAME)
            .map(|(_, m)| m);
        match major {
            None => {
                return Err(format!(
                    "kit.version `{}` is not {KIT_NAME}@<major>",
                    kit.version
                ));
            }
            Some(m) if m != KIT_MAJOR => {
                return Err(format!(
                    "kit.version {KIT_NAME}@{m} is not one this build has ({KIT_NAME}@{KIT_MAJOR})"
                ));
            }
            Some(_) => {}
        }
        if kit.modules.is_empty() {
            return Err("kit.modules lists no module".to_string());
        }
        if let Some(m) = kit
            .modules
            .iter()
            .find(|m| !KIT_MODULES.contains(&m.as_str()))
        {
            return Err(format!(
                "kit.modules: `{m}` is not a kit module ({})",
                KIT_MODULES.join(", ")
            ));
        }
    }
    let options = f.options.as_ref().map(|o| &o.properties);
    for (k, p) in &f.params {
        if !valid_option_key(k) || reserved_key(k) {
            return Err(format!("params: `{k}` is not an allowed param name"));
        }
        if options.is_some_and(|o| o.contains_key(k)) {
            return Err(format!("params: `{k}` is also an option"));
        }
        if crate::widgets::params::vocabulary_format(k).is_some() {
            return Err(format!("params: `{k}` is the package's {k} option"));
        }
        check_option(k, &p.as_option())
            .map_err(|e| e.replacen(&format!("options.{k}"), &format!("params.{k}"), 1))?;
        if let Some(step) = p.step {
            if !matches!(p.kind, OptionType::Number | OptionType::Integer) {
                return Err(format!(
                    "params.{k}: step applies to number and integer params only"
                ));
            }
            if !step.is_finite()
                || step <= 0.0
                || (p.kind == OptionType::Integer && step.fract() != 0.0)
            {
                return Err(format!(
                    "params.{k}: step must be above 0, and whole for an integer"
                ));
            }
        }
    }
    for k in f.selections.keys() {
        if !valid_option_key(k) || reserved_key(k) {
            return Err(format!(
                "selections: `{k}` is not an allowed selection name"
            ));
        }
        if options.is_some_and(|o| o.contains_key(k)) {
            return Err(format!("selections: `{k}` is also an option"));
        }
        if f.params.contains_key(k) {
            return Err(format!("selections: `{k}` is also a param"));
        }
        if crate::widgets::params::vocabulary_format(k).is_some() {
            return Err(format!("selections: `{k}` is the package's {k} option"));
        }
    }
    if let Some(e) = &f.extends {
        if origin == Origin::Builtin {
            return Err("extends: a built-in extends nothing".to_string());
        }
        if crate::builtins::by_ref(e).is_none() {
            return Err(format!("extends: `{e}` is not a built-in runtime"));
        }
    }
    Ok(())
}

/// The whole package (every file of its folder, by `/`-separated relative
/// path) checked: its manifest, the folder name and the entry.
pub fn check_package(
    reference: &str,
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<RuntimeManifest, String> {
    let fail = |e: String| format!("runtime {reference}: {e}");
    if let Some(p) = files.keys().find(|p| !valid_path(p)) {
        return Err(fail(format!("path `{p}` is not a plain relative path")));
    }
    let bytes = files
        .get(MANIFEST)
        .ok_or_else(|| fail(format!("{MANIFEST} is missing")))?;
    let text = std::str::from_utf8(bytes)
        .map_err(|e| fail(format!("{MANIFEST} is not valid JSON: {e}")))?;
    let m = parse_manifest(reference, text)?;
    if !files.contains_key(crate::bundle::fold::ENTRY) {
        return Err(fail(format!("{} is missing", crate::bundle::fold::ENTRY)));
    }
    Ok(m)
}

// ---- html folders -------------------------------------------------------------

/// The ref prefix of an html folder's runtime: `html:<folder>`.
pub const HTML_PREFIX: &str = "html:";

/// The folder an html folder's runtime ref names, without a trailing
/// slash, or `None` for any other ref.
pub fn html_folder(reference: &str) -> Option<&str> {
    reference
        .strip_prefix(HTML_PREFIX)
        .map(|f| f.trim_end_matches('/'))
        .filter(|f| !f.is_empty())
}

/// The runtime of an html folder: its files run as they are, from
/// `index.html`, with no options, params, kit or sources.
fn anonymous(folder: &str, files: &BTreeMap<String, Vec<u8>>) -> Result<RuntimeManifest, String> {
    let name = format!("{HTML_PREFIX}{folder}");
    if !files.contains_key(crate::bundle::fold::ENTRY) {
        return Err(format!(
            "runtime {name}: {} is missing",
            crate::bundle::fold::ENTRY
        ));
    }
    Ok(RuntimeManifest {
        title: folder.to_string(),
        name,
        version: String::new(),
        description: String::new(),
        authors: Vec::new(),
        license: String::new(),
        sources: BTreeMap::new(),
        options: None,
        capabilities: Capabilities::default(),
        poster: PosterStrategy::Render,
        kit: None,
        params: BTreeMap::new(),
        selections: BTreeMap::new(),
        extends: None,
    })
}

// ---- reading a runtime --------------------------------------------------------

/// A runtime folder of more files or bytes than this is refused.
pub const MAX_FILES: usize = 4096;
pub const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// What a walk reads, for its messages.
const HTML_FOLDER: &str = "html folder";
const RUNTIME_FOLDER: &str = "runtime folder";

/// The content digest: sha256 over every file in path order, its path and
/// its bytes each prefixed by their length.
fn digest(files: &BTreeMap<String, Vec<u8>>) -> String {
    let mut h = Sha256::new();
    let mut put = |bytes: &[u8]| {
        h.update((bytes.len() as u64).to_le_bytes());
        h.update(bytes);
    };
    for (path, bytes) in files {
        put(path.as_bytes());
        put(bytes);
    }
    crate::bundle::hex(&h.finalize())
}

/// Read one regular file found by the walk, refusing it if the path now
/// names something else (swapped for a symlink or another file between the
/// listing and the open) or resolves outside the folder.
fn read_pinned(
    path: &Path,
    listed: &std::fs::Metadata,
    dir: &Path,
    noun: &str,
) -> Result<Vec<u8>, String> {
    use std::io::Read as _;
    let shown = path.display();
    let f = std::fs::File::open(path).map_err(|e| format!("cannot read {shown}: {e}"))?;
    let m = f
        .metadata()
        .map_err(|e| format!("cannot read {shown}: {e}"))?;
    if !m.is_file() {
        return Err(format!("{shown} is not a regular file"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if (m.dev(), m.ino()) != (listed.dev(), listed.ino()) {
            return Err(format!("{shown} changed while the folder was read"));
        }
    }
    #[cfg(not(unix))]
    let _ = listed;
    let canon = dunce::canonicalize(path).map_err(|e| format!("cannot resolve {shown}: {e}"))?;
    if !canon.starts_with(dir) {
        return Err(format!("{shown} resolves outside the {noun}"));
    }
    let mut bytes = Vec::new();
    f.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("cannot read {shown}: {e}"))?;
    Ok(bytes)
}

/// Read every file under `cur` into `files`, by its path under `dir`.
fn walk(
    dir: &Path,
    cur: &Path,
    prefix: &str,
    files: &mut BTreeMap<String, Vec<u8>>,
    total: &mut u64,
    noun: &str,
) -> Result<(), String> {
    let rd = std::fs::read_dir(cur).map_err(|e| format!("cannot list {}: {e}", cur.display()))?;
    for entry in rd {
        let entry = entry.map_err(|e| format!("cannot list {}: {e}", cur.display()))?;
        let name = entry.file_name();
        let name = name
            .to_str()
            .ok_or_else(|| format!("a file name under {} is not UTF-8", cur.display()))?;
        let rel = if prefix.is_empty() {
            name.to_string()
        } else {
            format!("{prefix}/{name}")
        };
        let path = entry.path();
        let meta =
            std::fs::symlink_metadata(&path).map_err(|e| format!("cannot read {rel}: {e}"))?;
        let t = meta.file_type();
        if t.is_symlink() {
            return Err(format!(
                "the {noun} holds a symlink ({rel}): replace it with a copy"
            ));
        }
        if t.is_dir() {
            walk(dir, &path, &rel, files, total, noun)?;
        } else if t.is_file() {
            if files.len() >= MAX_FILES {
                return Err(format!("the {noun} holds more than {MAX_FILES} files"));
            }
            let bytes = read_pinned(&path, &meta, dir, noun)?;
            *total += bytes.len() as u64;
            if *total > MAX_BYTES {
                return Err(format!(
                    "the {noun} is larger than {} MiB",
                    MAX_BYTES / (1024 * 1024)
                ));
            }
            files.insert(rel, bytes);
        } else {
            return Err(format!(
                "{rel} in the {noun} is not a regular file or folder"
            ));
        }
    }
    Ok(())
}

/// A runtime read once: every file that was hashed, the manifest checked
/// on those bytes ([`check_package`], or [`anonymous`] for an html folder),
/// or why it is invalid. The exporter folds exactly these files.
#[derive(Debug, Clone, PartialEq)]
pub struct RuntimeSnapshot {
    /// `runtimes/<ref>`, or the html folder, root-relative.
    pub path: Utf8UnixPathBuf,
    pub files: BTreeMap<String, Vec<u8>>,
    pub digest: String,
    /// The checked manifest, or why the package is invalid.
    pub manifest: Result<RuntimeManifest, String>,
}

/// The message of a runtime folder that is not there.
pub fn not_installed(reference: &str) -> String {
    match html_folder(reference) {
        Some(folder) => format!("runtime {reference}: {folder} is not a folder of the project"),
        None => format!(
            "runtime {reference}: not installed in this project (no {RUNTIMES_DIR}/{reference}/{MANIFEST})"
        ),
    }
}

/// An invalid runtime's snapshot: nothing read is kept.
fn invalid_snapshot(path: Utf8UnixPathBuf, why: String) -> RuntimeSnapshot {
    let files = BTreeMap::new();
    RuntimeSnapshot {
        path,
        digest: digest(&files),
        files,
        manifest: Err(why),
    }
}

/// Read runtime `reference` of the project once: `runtimes/<ref>` (the
/// confined walk, then the package check) or an html folder
/// ([`snapshot_html`]). `Err` only when it is not there; one that cannot be
/// read or does not pass is a snapshot that says why.
pub fn snapshot_runtime(
    cx: &Core,
    root_id: &str,
    reference: &str,
) -> Result<RuntimeSnapshot, String> {
    if let Some(folder) = html_folder(reference) {
        return snapshot_html(cx, root_id, reference, folder);
    }
    let root = crate::fs::session_root(cx, root_id)?;
    if !valid_ref(reference) {
        return Err(format!(
            "runtime `{reference}` is not <name>@<major> (or names a reserved runtime)"
        ));
    }
    let path = Utf8UnixPathBuf::from(format!("{RUNTIMES_DIR}/{reference}"));
    let lexical = root.join(path.as_str());
    if std::fs::symlink_metadata(&lexical).is_err()
        || std::fs::symlink_metadata(lexical.join(MANIFEST)).is_err()
    {
        return Err(not_installed(reference));
    }
    let invalid = |e: String| invalid_snapshot(path.clone(), format!("runtime {reference}: {e}"));
    let dir = match crate::fs::resolve_in(cx, root_id, path.as_str()) {
        Ok(d) => d,
        Err(e) => return Ok(invalid(e)),
    };
    match crate::fs::rel_to(&root, &dir) {
        Ok(k) if k == path && dir.is_dir() => {}
        _ => {
            return Ok(invalid(format!(
                "{path} is a link or not a folder: install a copy of the runtime there"
            )));
        }
    }
    let mut files = BTreeMap::new();
    let mut total = 0;
    if let Err(e) = walk(&dir, &dir, "", &mut files, &mut total, RUNTIME_FOLDER) {
        return Ok(invalid(e));
    }
    // A package extending a built-in runs and is folded as the layered
    // result.
    let files = match layered(reference, &files) {
        Ok(Some(l)) => l,
        Ok(None) => files,
        Err(e) => return Ok(invalid_snapshot(path, e)),
    };
    Ok(RuntimeSnapshot {
        manifest: check_package(reference, &files),
        digest: digest(&files),
        path,
        files,
    })
}

/// An html folder read once, confined to the project (no symlink out, no
/// parent escape). `Err` when the folder is not there, lies outside the
/// project or is the project itself.
fn snapshot_html(
    cx: &Core,
    root_id: &str,
    reference: &str,
    folder: &str,
) -> Result<RuntimeSnapshot, String> {
    let root = crate::fs::session_root(cx, root_id)?;
    if std::fs::symlink_metadata(root.join(folder)).is_err() {
        return Err(not_installed(reference));
    }
    let dir = crate::fs::resolve_in(cx, root_id, folder)
        .map_err(|e| format!("runtime {reference}: {e}"))?;
    if !dir.is_dir() {
        return Err(not_installed(reference));
    }
    let path = crate::fs::rel_to(&root, &dir)?;
    if path.as_str().is_empty() {
        return Err(format!(
            "runtime {reference}: the project itself is not an html folder"
        ));
    }
    let mut files = BTreeMap::new();
    let mut total = 0;
    if let Err(e) = walk(&dir, &dir, "", &mut files, &mut total, HTML_FOLDER) {
        return Ok(invalid_snapshot(path, format!("runtime {reference}: {e}")));
    }
    Ok(RuntimeSnapshot {
        manifest: anonymous(folder, &files),
        digest: digest(&files),
        path,
        files,
    })
}

// ---- binding a widget -------------------------------------------------------

/// One widget bound to its runtime: its sources under their role keys (a
/// repeated role's second file is `<role>-2`, and so on), and its options
/// as typed, defaulted JSON.
#[derive(Debug, Clone, PartialEq)]
pub struct Bound {
    pub sources: Vec<(String, WidgetSource)>,
    pub options: Map<String, Value>,
}

/// Layout keys the macro records with the options; never runtime options.
const LAYOUT_KEYS: [&str; 2] = ["height", "width"];
/// Whether `key` is one the macro records for the exporter, never the
/// runtime: `inline`, and `remote` and `sha256` where a role may be
/// remote.
fn export_key(m: &RuntimeManifest, key: &str) -> bool {
    match key {
        "inline" => true,
        "remote" | "sha256" => m.sources.values().any(|s| s.remote),
        _ => false,
    }
}

/// A recorded option list checked against the runtime `r` declares in `m`:
/// every key declared and given once, every value converted to its type,
/// then the declared defaults. Layout and export keys are skipped, and
/// PDF-only options are checked but left out. Messages carry no widget
/// prefix.
pub fn bind_options(
    r: &str,
    m: &RuntimeManifest,
    recorded: &[crate::widgets::WidgetOption],
) -> Result<Map<String, Value>, String> {
    let empty = BTreeMap::new();
    let declared = m.options.as_ref().map_or(&empty, |o| &o.properties);
    let mut seen = BTreeSet::new();
    let mut options = Map::new();
    for o in recorded
        .iter()
        .filter(|o| !LAYOUT_KEYS.contains(&o.key.as_str()))
        .filter(|o| !export_key(m, &o.key))
    {
        let Some(spec) = declared.get(&o.key) else {
            return Err(format!("runtime {r} has no option `{}`", o.key));
        };
        if !seen.insert(o.key.as_str()) {
            return Err(format!("option {} is given twice", o.key));
        }
        let v = convert(&o.key, spec, &o.value)?;
        if !spec.pdf {
            options.insert(o.key.clone(), v);
        }
    }
    for (k, spec) in declared.iter().filter(|(_, s)| !s.pdf) {
        if let (false, Some(d)) = (options.contains_key(k), &spec.default) {
            options.insert(k.clone(), d.clone());
        }
    }
    Ok(options)
}

/// Check `w`'s sidecar record against the manifest of the runtime it names.
/// A custom widget's recorded `primary` (the macro's main argument) becomes
/// the primary role and every other role is named; a built-in's macro names
/// every role itself, its main argument first. Every role must be declared
/// and given once unless it repeats (any file will do); the main
/// argument's file given again under the primary role is the same source,
/// not a second one. Every required role must be given (a remote one may be
/// given as `remote=` instead); a runtime with no sources takes no main
/// argument; every option must be declared and convert to its type.
/// Messages are prefixed `widget <id>: `.
pub fn bind(w: &Widget, m: &RuntimeManifest) -> Result<Bound, String> {
    let id = &w.id;
    let r = w.runtime.as_deref().unwrap_or("");
    let fail = |e: String| format!("widget {id}: {e}");
    let builtin = w.kind.builtin().is_some();
    let main_role = m.primary_role();
    let main = if builtin {
        w.sources.iter().position(|s| s.role == main_role)
    } else {
        w.sources.iter().position(|s| s.role == PRIMARY)
    };
    let mut sources: Vec<(String, WidgetSource)> = Vec::new();
    let mut given: BTreeMap<String, u32> = BTreeMap::new();
    for (i, s) in w.sources.iter().enumerate() {
        let primary = !builtin && s.role == PRIMARY;
        if primary && m.sources.is_empty() {
            return Err(fail(format!(
                "runtime {r} takes no sources, so `{}` has no role: leave the main argument empty, {{}}",
                s.path
            )));
        }
        let role = if primary {
            main_role.to_string()
        } else {
            s.role.clone()
        };
        let Some(spec) = m
            .sources
            .get(&role)
            .filter(|_| primary || valid_role(&role))
        else {
            return Err(fail(format!("runtime {r} has no source role `{role}`")));
        };
        if spec.primary && Some(i) != main {
            match main.map(|j| &w.sources[j]) {
                Some(first) if first.path.as_str() == s.path.as_str() => continue,
                Some(_) => {
                    return Err(fail(format!(
                        "source role `{role}` is given twice: the main argument fills it, so leave it out of sources="
                    )));
                }
                None => {
                    return Err(fail(format!(
                        "source role `{role}` is the main argument: write {{{}}} as the main argument, not in sources=",
                        s.path
                    )));
                }
            }
        }
        let n = given.entry(role.clone()).or_insert(0);
        *n += 1;
        if *n > 1 && !spec.repeat {
            return Err(fail(format!("source role `{role}` is given twice")));
        }
        let key = if *n == 1 {
            role.clone()
        } else {
            format!("{role}-{n}")
        };
        sources.push((
            key,
            WidgetSource {
                role,
                path: s.path.clone(),
            },
        ));
    }
    let remote = w
        .options
        .iter()
        .any(|o| o.key == "remote" && !o.value.is_empty());
    for (role, spec) in m.sources.iter().filter(|(_, s)| s.required) {
        if !given.contains_key(role) && !(remote && spec.remote) {
            let how = match (spec.primary, spec.remote) {
                (true, false) => ": give its file as the main argument",
                (true, true) => ": give its file as the main argument, or remote= with sha256=",
                _ => "",
            };
            return Err(fail(format!("runtime {r} requires source {role}{how}")));
        }
    }
    let options = bind_options(r, m, &w.options).map_err(fail)?;
    Ok(Bound { sources, options })
}

#[cfg(test)]
pub(crate) mod tests;
