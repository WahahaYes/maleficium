//! Custom widget runtimes: the package an author installs under
//! `<project>/runtimes/<name>@<major>/`, its `runtime.json`, the checks a
//! package passes before it can be approved, and the binding of one
//! widget's sidecar record to the runtime it names.
//!
//! Nothing here reads the disk: the approval snapshot
//! ([`crate::widget_approval::snapshot_runtime`]) reads a package folder
//! once and hands its files to [`check_package`], and the exporter binds
//! each widget with [`bind`] against the manifest of that same snapshot.

pub mod layer;
pub mod origins;
pub mod scan;
pub use layer::layered;

use crate::widgets::{Widget, WidgetCsp, WidgetSource};

use maleficium_structure::patterns;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// The project folder that holds installed runtimes.
pub const RUNTIMES_DIR: &str = "runtimes";
/// A package's manifest, at the top of its folder.
pub const MANIFEST: &str = "runtime.json";
/// The sidecar role the macro's mandatory argument is recorded under; bind
/// maps it to the runtime's primary role.
pub const PRIMARY: &str = "primary";
/// The base contract of a package.
pub const CONTRACT: u64 = 1;
/// The contract of the built-in runtimes this build embeds
/// ([`crate::builtins`]): contract 1 plus repeatable and remote roles,
/// option formats, PDF-only options and a poster strategy.
pub const BUILTIN_CONTRACT: u64 = 2;
/// The composable contract: its owner's contract plus `kit`, `params`,
/// `selections` and, for a package, `extends`. Contract 2's additions stay built-in only.
pub const COMPOSABLE_CONTRACT: u64 = 3;
/// The kit a manifest may pin: `m-kit@<major>`, this major only.
pub const KIT_NAME: &str = "m-kit";
pub const KIT_MAJOR: u32 = 1;
/// The modules of the kit: one file each under `embed-runtime/src/kit/`.
pub const KIT_MODULES: &[&str] = &[
    "controls", "scales", "axes", "legend", "tooltip", "layout", "chart", "table", "scene3d",
    "plotly",
];
/// Name prefixes the package keeps for itself.
pub const RESERVED_PREFIXES: [&str; 2] = ["m-", "maleficium"];
/// Option keys no runtime may declare: `\interactiveruntime`'s own
/// arguments and the sidecar's `sources` and `primary`. Every other key
/// belongs to the runtime that declares it.
pub const MACRO_KEYS: [&str; 11] = [
    "runtime", "poster", "height", "width", "id", "alt", "sources", "primary", "inline", "plate",
    "bind",
];
/// Licences a runtime and every library it vendors may carry.
pub const LICENSES: [&str; 11] = [
    "MIT",
    "MIT-0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "Apache-2.0",
    "ISC",
    "Zlib",
    "0BSD",
    "CC0-1.0",
    "Unlicense",
    "OFL-1.1",
];
/// A source role's size cap when its manifest gives none, and the largest
/// it may give.
pub const DEFAULT_MAX_BYTES: u64 = 104_857_600;
pub const MAX_MAX_BYTES: u64 = 536_870_912;

const MAX_ROLES: usize = 8;
const MAX_EXTENSIONS: usize = 16;
const MAX_OPTIONS: usize = 32;
const MAX_ENUM: usize = 32;
const MAX_STRING: usize = 200;
const MAX_AUTHORS: usize = 16;
const MAX_VENDORED: usize = 64;
const MAX_VENDORED_FILES: usize = 256;
const MAX_PARAMS: usize = 16;
const MAX_SELECTIONS: usize = 8;
const VENDOR_DIR: &str = "vendor/";
const SAMPLES_DIR: &str = "samples/";

/// Metadata every package may carry, whatever its manifest says: the
/// manifest, the top-level readme and licence, and the samples. Never folded
/// into the widget, so the scanner skips exactly these.
pub fn is_package_metadata(path: &str) -> bool {
    matches!(path, MANIFEST | "README.md" | "LICENSE") || path.starts_with(SAMPLES_DIR)
}

/// A name a package may not take: a built-in's, `html` or `custom`.
pub fn reserved_name(n: &str) -> bool {
    matches!(n, "html" | "custom") || crate::builtins::by_name(n).is_some()
}

/// A runtime name: the name pattern, not reserved.
pub fn valid_name(n: &str) -> bool {
    patterns::RUNTIME_NAME.is_match(n)
        && !reserved_name(n)
        && !RESERVED_PREFIXES.iter().any(|p| n.starts_with(p))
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

fn allowed_license(l: &str) -> bool {
    LICENSES.contains(&l)
}

fn license_list() -> String {
    LICENSES.join(", ")
}

fn plain_text(s: &str, min: usize, max: usize) -> bool {
    let n = s.chars().count();
    n >= min && n <= max && !s.chars().any(char::is_control)
}

// ---- runtime.json -----------------------------------------------------------

/// One source role a runtime accepts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SourceRole {
    #[serde(default)]
    pub primary: bool,
    pub required: bool,
    pub extensions: Vec<String>,
    #[serde(default = "default_max_bytes")]
    pub max_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Contract 2: the role may be given more than once.
    #[serde(default, skip_serializing_if = "is_false")]
    pub repeat: bool,
    /// Contract 2: a `remote=` https URL with its `sha256=` may stand in
    /// for the local file.
    #[serde(default, skip_serializing_if = "is_false")]
    pub remote: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

fn default_max_bytes() -> u64 {
    DEFAULT_MAX_BYTES
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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

/// Contract 2: the canonical form an option's value is checked and
/// rewritten to, by the poster parameters' rules ([`crate::widgets::params`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OptionFormat {
    Camera,
    Size,
    Background,
    Scale,
    /// A moment of the source media, in seconds: an `author` runtime's
    /// widget that gives it has its poster rendered from that frame.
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

/// Contract 2: where a widget's poster comes from when the document gives
/// none. `render` snapshots the live runtime, `crop` cuts the widget's
/// typeset area from the PDF, `author` requires `poster=`, or a moment of
/// the media when the runtime declares a `time` option and the widget
/// gives it (the frame there is rendered).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PosterStrategy {
    #[default]
    Render,
    Crop,
    Author,
}

/// One option a runtime declares.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    /// Contract 2: the value's canonical form.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<OptionFormat>,
    /// Contract 2: for the PDF only (the LaTeX package and the exporter
    /// read it), never the runtime.
    #[serde(default, skip_serializing_if = "is_false")]
    pub pdf: bool,
}

/// The `options` object: a closed JSON-Schema-shaped object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OptionsSchema {
    #[serde(rename = "type")]
    pub kind: String,
    pub additional_properties: bool,
    pub properties: BTreeMap<String, OptionSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Capabilities {
    pub webgl: bool,
    /// Whether the runtime may compile WebAssembly: contract 1 packages
    /// omit it (they never use WASM), so it defaults to false.
    #[serde(default)]
    pub wasm: bool,
    /// The video players the runtime may ask the reader to frame over it
    /// (the bridge's `play`): a widget frame has no origin, so a player
    /// can only be made by the reader page.
    #[serde(default)]
    pub players: Vec<Player>,
}

/// A video provider whose player the reader frames for a runtime that
/// declares it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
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

/// A library a package carries a copy of under `vendor/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Vendored {
    pub name: String,
    pub version: String,
    pub license: String,
    /// Where the copy came from: a claim shown to the user, never fetched.
    pub source: String,
    /// The copy's files and licence; empty for a built-in, whose build
    /// bundles the library.
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub license_file: String,
}

/// Contract 3: the kit a runtime runs on, one pin for every module it lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kit {
    /// `m-kit@<major>`.
    pub version: String,
    /// The modules spliced into the widget, each once.
    pub modules: Vec<String>,
}

/// Contract 3: a value the widget owns and draws its own control for,
/// private unless the document exports it under a document name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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

/// Contract 3: what a selection holds. `keys` is a set of data keys
/// (strings or numbers), `interval` one numeric range `[low, high]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SelectionKind {
    Keys,
    Interval,
}

impl SelectionKind {
    pub fn word(self) -> &'static str {
        match self {
            SelectionKind::Keys => "keys",
            SelectionKind::Interval => "interval",
        }
    }
}

/// Contract 3: a selection the widget reads and sets (a brush, a picked
/// set of points), shared under a document name with every widget that
/// binds the same name. Any of them may set it; none owns it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    pub version: String,
    pub title: String,
    pub description: String,
    pub authors: Vec<String>,
    pub license: String,
    pub sources: BTreeMap<String, SourceRole>,
    pub options: Option<OptionsSchema>,
    pub capabilities: Capabilities,
    /// The origins the runtime's frames may reach, checked like a widget's.
    #[serde(skip_serializing_if = "WidgetCsp::is_empty")]
    pub origins: WidgetCsp,
    pub vendored: Vec<Vendored>,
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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ManifestFile {
    contract: u64,
    name: String,
    version: String,
    title: String,
    description: String,
    authors: Vec<String>,
    license: String,
    sources: BTreeMap<String, SourceRole>,
    #[serde(default)]
    options: Option<OptionsSchema>,
    capabilities: Capabilities,
    #[serde(default)]
    origins: WidgetCsp,
    vendored: Vec<Vendored>,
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

/// Who wrote a manifest: a project's package (contract 1), this build (a
/// built-in, contract 2), or a package layered on a built-in ([`layered`]),
/// whose inherited fields keep the built-in's meaning.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    Package,
    Builtin,
    Layered,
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

    /// Every file a vendored entry names, its licence file included.
    pub fn vendored_files(&self) -> BTreeSet<String> {
        self.vendored
            .iter()
            .flat_map(|v| v.files.iter().chain(std::iter::once(&v.license_file)))
            .cloned()
            .collect()
    }

    /// Package files that are metadata, never folded: [`is_package_metadata`]
    /// plus every vendored licence file.
    pub fn is_metadata(&self, path: &str) -> bool {
        is_package_metadata(path) || self.vendored.iter().any(|v| v.license_file == path)
    }
}

/// `options.<k>`'s rules, the default included.
fn check_option(k: &str, o: &OptionSpec) -> Result<(), String> {
    let bad = |rule: &str| Err(format!("options.{k}: {rule}"));
    if let Some(d) = &o.description
        && !plain_text(d, 0, MAX_STRING)
    {
        return bad("description must be at most 200 characters, no control characters");
    }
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
    if let Some(n) = o.max_length
        && !(1..=MAX_STRING).contains(&n)
    {
        return bad("maxLength must be 1 to 200");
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
        if c.is_empty() || c.len() > MAX_ENUM {
            return bad("enum must list 1 to 32 values");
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
            let max = o.max_length.unwrap_or(MAX_STRING);
            if s.chars().count() > max {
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

/// Parse and check one `runtime.json` of the package `reference`
/// (`<name>@<major>`, its folder name). Every message is prefixed
/// `runtime <ref>: `.
pub fn parse_manifest(reference: &str, text: &str) -> Result<RuntimeManifest, String> {
    let layered = serde_json::from_str::<Value>(text)
        .ok()
        .is_some_and(|v| v.get("extends").is_some());
    let origin = if layered {
        Origin::Layered
    } else {
        Origin::Package
    };
    parse_inner(reference, text, origin).map_err(|e| format!("runtime {reference}: {e}"))
}

/// Parse and check a built-in's embedded `runtime.json` (contract 2): its
/// name is a reserved one, and its vendored libraries list no files.
pub(crate) fn parse_builtin(reference: &str, text: &str) -> Result<RuntimeManifest, String> {
    parse_inner(reference, text, Origin::Builtin)
        .map_err(|e| format!("built-in runtime {reference}: {e}"))
}

fn parse_inner(reference: &str, text: &str, origin: Origin) -> Result<RuntimeManifest, String> {
    if text.len() > crate::widgets::MAX_MANIFEST_BYTES {
        return Err(format!("{MANIFEST} is larger than 64 KiB"));
    }
    let split = match origin {
        Origin::Package | Origin::Layered => split_ref(reference),
        Origin::Builtin => {
            split_any_ref(reference).filter(|(n, _)| patterns::RUNTIME_NAME.is_match(n))
        }
    };
    let (folder_name, major) =
        split.ok_or_else(|| format!("`{reference}` is not <name>@<major>"))?;
    let raw: Value =
        serde_json::from_str(text).map_err(|e| format!("{MANIFEST} is not valid JSON: {e}"))?;
    let base = match origin {
        Origin::Package | Origin::Layered => CONTRACT,
        Origin::Builtin => BUILTIN_CONTRACT,
    };
    if let Some(c) = raw.get("contract")
        && c.as_u64() != Some(base)
        && c.as_u64() != Some(COMPOSABLE_CONTRACT)
    {
        return Err(format!(
            "contract must be {base} or {COMPOSABLE_CONTRACT}, found {c}"
        ));
    }
    let f: ManifestFile = serde_json::from_value(raw).map_err(|e| format!("{MANIFEST}: {e}"))?;
    check_composable(&f, origin)?;
    if origin == Origin::Package {
        check_contract_1(&f)?;
    }
    if f.name != folder_name {
        return Err(format!("name `{}` does not match its folder", f.name));
    }
    let version_major = patterns::RUNTIME_VERSION
        .captures(&f.version)
        .and_then(|c| c.get(1))
        .and_then(|m| m.as_str().parse::<u32>().ok());
    if version_major != Some(major) {
        return Err(format!(
            "version `{}` is not MAJOR.MINOR.PATCH with major {major}",
            f.version
        ));
    }
    if !plain_text(&f.title, 1, 80) {
        return Err("title must be 1 to 80 characters, no control characters".to_string());
    }
    if !plain_text(&f.description, 0, 500) {
        return Err(
            "description must be at most 500 characters, no control characters".to_string(),
        );
    }
    if f.authors.is_empty() || f.authors.len() > MAX_AUTHORS {
        return Err("authors must list 1 to 16 names".to_string());
    }
    if f.authors
        .iter()
        .any(|a| !(1..=100).contains(&a.chars().count()))
    {
        return Err("authors: each name must be 1 to 100 characters".to_string());
    }
    if !allowed_license(&f.license) {
        return Err(format!(
            "license `{}` is not on the allowlist ({})",
            f.license,
            license_list()
        ));
    }
    if f.sources.len() > MAX_ROLES {
        return Err("sources: a runtime takes at most 8 roles".to_string());
    }
    // A runtime that only follows params may take no sources (contract 3).
    if f.sources.is_empty() && f.contract != COMPOSABLE_CONTRACT {
        return Err(format!(
            "sources: a runtime with no sources needs contract {COMPOSABLE_CONTRACT}"
        ));
    }
    for (r, s) in &f.sources {
        if !valid_role(r) {
            return Err(format!("sources: `{r}` is not a role name"));
        }
        if s.extensions.is_empty() || s.extensions.len() > MAX_EXTENSIONS {
            return Err(format!("sources.{r}: extensions must list 1 to 16 values"));
        }
        if let Some(e) = s
            .extensions
            .iter()
            .find(|e| !patterns::RUNTIME_EXTENSION.is_match(e))
        {
            return Err(format!("sources.{r}: `{e}` is not a plain extension"));
        }
        if !(1..=MAX_MAX_BYTES).contains(&s.max_bytes) {
            return Err(format!(
                "sources.{r}: maxBytes must be 1 to {MAX_MAX_BYTES}"
            ));
        }
        if let Some(d) = &s.description
            && !plain_text(d, 0, MAX_STRING)
        {
            return Err(format!(
                "sources.{r}: description must be at most 200 characters, no control characters"
            ));
        }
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
        if o.properties.len() > MAX_OPTIONS {
            return Err("options: at most 32 properties".to_string());
        }
        for (k, spec) in &o.properties {
            if !valid_option_key(k) || MACRO_KEYS.contains(&k.as_str()) {
                return Err(format!("options: `{k}` is not an allowed option name"));
            }
            // A vocabulary key has its one format; a package (contract 1)
            // states none and gets it.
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
    if f.vendored.len() > MAX_VENDORED {
        return Err("vendored: at most 64 entries".to_string());
    }
    for v in &f.vendored {
        let n = &v.name;
        if !patterns::VENDORED_NAME.is_match(n) {
            return Err(format!("vendored `{n}` is not a plain library name"));
        }
        if !patterns::VENDORED_VERSION.is_match(&v.version) {
            return Err(format!(
                "vendored {n}: version `{}` is not plain",
                v.version
            ));
        }
        if !allowed_license(&v.license) {
            return Err(format!(
                "vendored {n}: license `{}` is not on the allowlist",
                v.license
            ));
        }
        if v.source.chars().count() > 2048 {
            return Err(format!(
                "vendored {n}: source is longer than 2048 characters"
            ));
        }
        // A layered package's inherited libraries list no files (its own
        // list theirs: [`layered`] checks).
        if origin == Origin::Layered && v.files.is_empty() && v.license_file.is_empty() {
            continue;
        }
        if origin == Origin::Builtin {
            if !v.files.is_empty() || !v.license_file.is_empty() {
                return Err(format!(
                    "vendored {n}: a built-in lists no files, its build bundles the library"
                ));
            }
            continue;
        }
        if v.license_file.is_empty() {
            return Err(format!("vendored {n}: licenseFile is missing"));
        }
        if v.files.is_empty() || v.files.len() > MAX_VENDORED_FILES {
            return Err(format!("vendored {n}: files must list 1 to 256 paths"));
        }
        for p in v.files.iter().chain(std::iter::once(&v.license_file)) {
            if !valid_path(p) {
                return Err(format!("path `{p}` is not a plain relative path"));
            }
            if !p.starts_with(VENDOR_DIR) {
                return Err(format!("vendored {n}: {p} is not under {VENDOR_DIR}"));
            }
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
        origins: origins::declared_origins(MANIFEST, &f.origins, &WidgetCsp::default())?,
        vendored: f.vendored,
        poster: f.poster.unwrap_or_default(),
        kit: f.kit,
        params: f.params,
        selections: f.selections,
        extends: f.extends,
    })
}

/// Contract 3's fields: only under contract 3, and each well formed. A
/// param's name is an option key no option of this runtime uses.
fn check_composable(f: &ManifestFile, origin: Origin) -> Result<(), String> {
    let used = [
        ("kit", f.kit.is_some()),
        ("params", !f.params.is_empty()),
        ("selections", !f.selections.is_empty()),
        ("extends", f.extends.is_some()),
    ];
    if f.contract != COMPOSABLE_CONTRACT {
        if let Some((k, _)) = used.iter().find(|(_, on)| *on) {
            return Err(format!("`{k}` needs contract {COMPOSABLE_CONTRACT}"));
        }
        return Ok(());
    }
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
        if kit.modules.is_empty() || kit.modules.len() > KIT_MODULES.len() {
            return Err(format!(
                "kit.modules must list 1 to {} modules",
                KIT_MODULES.len()
            ));
        }
        let mut seen = BTreeSet::new();
        for m in &kit.modules {
            if !KIT_MODULES.contains(&m.as_str()) {
                return Err(format!(
                    "kit.modules: `{m}` is not a kit module ({})",
                    KIT_MODULES.join(", ")
                ));
            }
            if !seen.insert(m) {
                return Err(format!("kit.modules lists `{m}` twice"));
            }
        }
    }
    if f.params.len() > MAX_PARAMS {
        return Err(format!("params: at most {MAX_PARAMS} params"));
    }
    let options = f.options.as_ref().map(|o| &o.properties);
    for (k, p) in &f.params {
        if !valid_option_key(k) || MACRO_KEYS.contains(&k.as_str()) {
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
    if f.selections.len() > MAX_SELECTIONS {
        return Err(format!("selections: at most {MAX_SELECTIONS} selections"));
    }
    for (k, sel) in &f.selections {
        if !valid_option_key(k) || MACRO_KEYS.contains(&k.as_str()) {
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
        if let Some(d) = &sel.description
            && !plain_text(d, 0, MAX_STRING)
        {
            return Err(format!(
                "selections.{k}: description must be at most 200 characters, no control characters"
            ));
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

/// A package's manifest uses none of contract 2's additions.
fn check_contract_1(f: &ManifestFile) -> Result<(), String> {
    let only = |what: String| Err(format!("{what} needs contract 2, which only built-ins use"));
    if f.poster.is_some() {
        return only("poster".to_string());
    }
    for (r, s) in &f.sources {
        if s.repeat {
            return only(format!("sources.{r}.repeat"));
        }
        if s.remote {
            return only(format!("sources.{r}.remote"));
        }
    }
    let empty = BTreeMap::new();
    for (k, o) in f.options.as_ref().map_or(&empty, |o| &o.properties) {
        if o.format.is_some() {
            return only(format!("options.{k}.format"));
        }
        if o.pdf {
            return only(format!("options.{k}.pdf"));
        }
    }
    Ok(())
}

fn extension(path: &str) -> Option<String> {
    let base = path.rsplit('/').next().unwrap_or(path);
    base.rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .filter(|e| !e.is_empty())
}

/// The whole package (every file of its folder, by `/`-separated relative
/// path) checked: its manifest, the folder name, the entry, the vendored
/// files and licences, and a sample per required role.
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
    if bytes.len() > crate::widgets::MAX_MANIFEST_BYTES {
        return Err(fail(format!("{MANIFEST} is larger than 64 KiB")));
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|e| fail(format!("{MANIFEST} is not valid JSON: {e}")))?;
    let m = parse_manifest(reference, text)?;
    if !files.contains_key(crate::bundle::fold::ENTRY) {
        return Err(fail(format!("{} is missing", crate::bundle::fold::ENTRY)));
    }
    // A built-in's libraries, which a layered package inherits, list no
    // files: its build bundles them.
    for v in m
        .vendored
        .iter()
        .filter(|v| !v.files.is_empty() || !v.license_file.is_empty())
    {
        for p in v.files.iter().chain(std::iter::once(&v.license_file)) {
            if !files.contains_key(p) {
                return Err(fail(format!("vendored {}: {p} is missing", v.name)));
            }
        }
    }
    for (role, s) in m.sources.iter().filter(|(_, s)| s.required) {
        let found = files.keys().any(|p| {
            p.starts_with(SAMPLES_DIR) && extension(p).is_some_and(|e| s.extensions.contains(&e))
        });
        if !found {
            let exts: Vec<String> = s.extensions.iter().map(|e| format!(".{e}")).collect();
            return Err(fail(format!(
                "samples/ has no {} file for required role {role}",
                exts.join(" or ")
            )));
        }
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
/// `index.html`, with no params, kit or sources, under the origins its
/// `widget.json` and its widgets' `framedomains=`/`resourcedomains=`
/// declare. Those two options are the PDF's only: the runtime never sees
/// them.
pub fn anonymous(
    folder: &str,
    files: &BTreeMap<String, Vec<u8>>,
    origins: WidgetCsp,
) -> Result<RuntimeManifest, String> {
    let name = format!("{HTML_PREFIX}{folder}");
    if !files.contains_key(crate::bundle::fold::ENTRY) {
        return Err(format!(
            "runtime {name}: {} is missing",
            crate::bundle::fold::ENTRY
        ));
    }
    let origin_option = OptionSpec {
        kind: OptionType::String,
        default: None,
        description: None,
        choices: None,
        minimum: None,
        maximum: None,
        max_length: None,
        format: None,
        pdf: true,
    };
    Ok(RuntimeManifest {
        title: folder.to_string(),
        name,
        version: String::new(),
        description: String::new(),
        authors: Vec::new(),
        license: String::new(),
        sources: BTreeMap::new(),
        options: Some(OptionsSchema {
            kind: "object".to_string(),
            additional_properties: false,
            properties: origins::ORIGIN_OPTIONS
                .iter()
                .map(|k| (k.to_string(), origin_option.clone()))
                .collect(),
        }),
        capabilities: Capabilities {
            webgl: false,
            wasm: false,
            players: Vec::new(),
        },
        origins,
        vendored: Vec::new(),
        poster: PosterStrategy::Render,
        kit: None,
        params: BTreeMap::new(),
        selections: BTreeMap::new(),
        extends: None,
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
/// Whether `key` is one a built-in's macro records for the exporter, never
/// the runtime: `inline`, and `remote` and `sha256` where a role may be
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
/// then the declared defaults. A built-in's layout and export keys are
/// skipped, and its PDF-only options are checked but left out. Messages
/// carry no widget prefix.
pub fn bind_options(
    r: &str,
    m: &RuntimeManifest,
    builtin: bool,
    recorded: &[crate::widgets::WidgetOption],
) -> Result<Map<String, Value>, String> {
    let empty = BTreeMap::new();
    let declared = m.options.as_ref().map_or(&empty, |o| &o.properties);
    let mut seen = BTreeSet::new();
    let mut options = Map::new();
    for o in recorded
        .iter()
        .filter(|o| !LAYOUT_KEYS.contains(&o.key.as_str()))
        .filter(|o| !(builtin && export_key(m, &o.key)))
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
/// every role itself, its main argument first. Every role must be declared,
/// given once unless it repeats, with an accepted extension; the main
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
        let ext = extension(s.path.as_str()).unwrap_or_default();
        if !spec.extensions.contains(&ext) {
            return Err(fail(format!(
                "source {role}: `{}` has extension `.{ext}`; runtime {r} accepts {}",
                s.path,
                spec.extensions
                    .iter()
                    .map(|e| format!(".{e}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )));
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
    let remote = builtin
        && w.options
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
    let options = bind_options(r, m, builtin, &w.options).map_err(fail)?;
    Ok(Bound { sources, options })
}

/// A bound source's size against its role's cap (the exporter knows the
/// size once it hashes the file).
pub fn check_size(w: &Widget, m: &RuntimeManifest, role: &str, bytes: u64) -> Result<(), String> {
    let r = w.runtime.as_deref().unwrap_or("");
    let max = m.sources.get(role).map_or(0, |s| s.max_bytes);
    if bytes > max {
        return Err(format!(
            "widget {}: source {role} is {bytes} bytes; runtime {r} accepts at most {max}",
            w.id
        ));
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests;
