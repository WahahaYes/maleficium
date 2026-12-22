//! The paper bundle manifest (format 2) as types: the exporter builds a
//! [`BundleManifest`] and serializes it, and reading one back refuses
//! unknown keys and values outside its closed sets. Its JSON Schema and
//! TypeScript are generated into `embed-runtime/schemas/` with the
//! `runtime.json` and bridge `init` shapes ([`files`]).

use crate::runtimes::{Capabilities, OptionType, Player, SelectionKind};
use crate::theme::Mode;
use crate::widgets::{Contents, Measure, PdfLink, WidgetType};
use maleficium_events::BundleProfile;
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use ts_rs::TS;

/// The manifest format version this build writes and reads.
pub const FORMAT_VERSION: u32 = 2;

/// A paper bundle's `manifest.json` (the single-file page's
/// `#mfw-manifest` island).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schemars(title = "maleficium paper bundle manifest, format 2")]
pub struct BundleManifest {
    pub format: Format,
    #[serde(deserialize_with = "format_version")]
    #[schemars(extend("const" = 2))]
    #[ts(type = "2")]
    pub format_version: u32,
    pub generator: Generator,
    pub source: Source,
    pub profile: BundleProfile,
    pub paper: Paper,
    pub pdf: Pdf,
    pub theme: ThemeRecord,
    /// In document order.
    pub widgets: Vec<WidgetRecord>,
    /// The video players the reader frames when a widget asks.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub players: BTreeSet<Player>,
    /// Every runtime a live widget runs, by ref (`<name>@<major>`), built-in
    /// or custom.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub runtimes: BTreeMap<String, RuntimeRecord>,
    /// The kit modules the widgets run, stored once each.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub kit: Option<KitRecord>,
    /// Every source, by key.
    pub assets: BTreeMap<String, AssetRecord>,
}

fn format_version<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    let v = u32::deserialize(d)?;
    if v != FORMAT_VERSION {
        return Err(serde::de::Error::custom(format!(
            "formatVersion {v} is not {FORMAT_VERSION}"
        )));
    }
    Ok(v)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub enum Format {
    #[serde(rename = "maleficium-paper-bundle")]
    PaperBundle,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct Generator {
    pub name: GeneratorName,
    pub version: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "lowercase")]
pub enum GeneratorName {
    Maleficium,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct Source {
    /// `sha256:<hex>` over the project's source files (those a source zip
    /// holds: no hidden names or compile outputs), each as
    /// `<path>\0<sha256 hex>\n` with `/` separators in path order, then
    /// `profile\0<profile>\nmain\0<main_rel>\n`: a host compares it to tell
    /// whether a frozen export still matches its source.
    pub digest: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct Paper {
    pub title: String,
    pub authors: Vec<Author>,
    #[serde(rename = "abstract", default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub abstract_text: Option<String>,
    pub reader: ReaderRecord,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct Author {
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub affiliations: Vec<String>,
}

/// The document's reader settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReaderRecord {
    pub contents: Contents,
    pub measure: Measure,
    pub pdf_link: PdfLink,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct Pdf {
    /// `paper.pdf` beside a folder's page; null in a single file, which
    /// carries the PDF only in `#pdf-link`, when `paper.reader.pdfLink` is
    /// not off.
    pub path: Option<String>,
    pub sha256: String,
    pub bytes: u64,
    pub pages: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ThemeRecord {
    pub id: String,
    pub contract_version: u32,
}

/// One widget as the bundle carries it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct WidgetRecord {
    pub id: String,
    /// `folder`, `custom`, or the name of the built-in runtime that runs it.
    #[serde(rename = "type")]
    #[schemars(with = "String")]
    #[ts(as = "String")]
    pub kind: WidgetType,
    /// A folder widget's folder, from the project root. Its page is
    /// `<folder>/index.html`, a file of a folder bundle and a document of a
    /// single file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub folder: Option<String>,
    /// A folder widget's options, percent-encoded as `name=value&...`: the
    /// fragment of its page's address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub fragment: Option<String>,
    /// The runtime's ref, listed in `runtimes` when the widget is live.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub runtime: Option<String>,
    /// Why a custom widget exports as its poster only; absent when live.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub fallback: Option<FallbackCause>,
    /// `widgets/<id>/index.html` in a folder bundle, when a runtime runs it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub entry: Option<String>,
    /// The kit modules spliced into its document at mount, dependencies
    /// first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kit: Vec<String>,
    /// The LaTeX `\label` of the enclosing float.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub label: Option<String>,
    /// The float's number as the PDF renders it (`3`, `3b`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub figure: Option<String>,
    /// The text alternative, empty when the author gave none.
    pub alt: String,
    /// The runtime's inputs by role: asset keys.
    pub sources: BTreeMap<String, String>,
    /// The runtime's options, typed and defaulted; absent when the widget
    /// falls back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    #[ts(type = "Record<string, unknown>")]
    pub options: Option<Map<String, Value>>,
}

/// Why a custom widget exports as its poster.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "kebab-case")]
pub enum FallbackCause {
    RuntimeMissing,
    RuntimeInvalid,
}

/// A runtime a live widget runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct RuntimeRecord {
    pub name: String,
    pub version: String,
    /// True for a runtime the app embeds, false for a project's package.
    pub builtin: bool,
    /// A package's content digest, or a built-in's host document hash.
    pub digest: String,
    /// The licence the runtime names, free text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub license: Option<String>,
    pub capabilities: Capabilities,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct KitRecord {
    /// `m-kit@<major>`.
    pub version: String,
    pub modules: BTreeMap<String, KitModuleRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct KitModuleRecord {
    pub sha256: String,
    pub bytes: u64,
    /// The kit modules this one reads, spliced before it.
    pub deps: Vec<String>,
    /// `kit/<name>.js` in a folder bundle; absent in a single file, whose
    /// page holds the script.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub path: Option<String>,
}

/// A source: where its bytes are, and what they are (its
/// sha256, size, mime type and the project-relative path it came from).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "mode", rename_all = "lowercase", deny_unknown_fields)]
pub enum AssetRecord {
    /// A file beside a folder's page, `assets/<sha256>.bin` whatever its type.
    Bundled {
        path: String,
        sha256: String,
        bytes: u64,
        mime: String,
        source: String,
    },
    /// Base64 in the page's `#mfw-assets` island, under its sha256.
    Inline {
        sha256: String,
        bytes: u64,
        mime: String,
        source: String,
    },
    /// Fetched by the runtime from its https url.
    Remote {
        url: String,
        sha256: String,
        bytes: u64,
        mime: String,
        source: String,
    },
}

/// The bridge `init` message (docs/RUNTIMES.md, Bridge messages): what a
/// widget frame gets once it sends `ready`. The reader page sends it in
/// protocol 1, with each source's bytes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BridgeInit {
    #[serde(rename = "type")]
    pub kind: InitType,
    #[ts(type = "1 | 2")]
    pub protocol: u8,
    pub widget_id: String,
    pub runtime: String,
    pub alt: String,
    /// The runtime's options, typed and defaulted.
    #[ts(type = "Record<string, unknown>")]
    pub options: Map<String, Value>,
    pub theme: InitTheme,
    /// Each source by role.
    pub sources: BTreeMap<String, SourceMeta>,
    /// Protocol 2: the document params the widget binds, by local name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub params: Option<BTreeMap<String, BoundParam>>,
    /// Protocol 2: the document selections the widget binds, by local name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub selections: Option<BTreeMap<String, BoundSelection>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub enum InitType {
    #[serde(rename = "init")]
    Init,
}

/// The colour mode a widget renders in and its theme's tokens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct InitTheme {
    pub mode: Mode,
    pub tokens: BTreeMap<String, String>,
}

/// One source as `init` names it; its bytes travel beside it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct SourceMeta {
    pub name: String,
    pub mime: String,
    pub sha256: String,
}

/// One document param as a widget binds it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct BoundParam {
    #[ts(type = "string | number | boolean")]
    pub value: Value,
    /// Whether this widget owns the param and may set it.
    pub writable: bool,
    #[serde(rename = "type")]
    pub kind: OptionType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub minimum: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub maximum: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub step: Option<f64>,
    #[serde(rename = "enum", default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub choices: Option<Vec<String>>,
}

/// One document selection as a widget binds it: a set of keys, a
/// `[low, high]` range, or null when nothing is selected.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct BoundSelection {
    pub kind: SelectionKind,
    #[ts(type = "(string | number)[] | null")]
    pub value: Value,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The files `embed-runtime/schemas/` holds, by name: the JSON Schemas of
    /// the bundle manifest, `runtime.json` and the bridge `init` message, and
    /// the TypeScript of the manifest and `init` with every type they use.
    fn files() -> Vec<(&'static str, String)> {
        const NOTE: &str = "Generated from src-tauri/core (maleficium-core). Do not edit: change the Rust types, then run MALEFICIUM_WRITE_TS=1 cargo test";
        let schema = |mut s: schemars::Schema| {
            s.insert("$comment".into(), NOTE.into());
            serde_json::to_string_pretty(&s).unwrap_or_default() + "\n"
        };
        let cfg = ts_rs::Config::new().with_large_int("number");
        let mut decls = Decls {
            cfg: &cfg,
            out: BTreeMap::new(),
        };
        ts_rs::TypeVisitor::visit::<BundleManifest>(&mut decls);
        ts_rs::TypeVisitor::visit::<BridgeInit>(&mut decls);
        let mut ts = format!("// {NOTE}\n");
        for d in decls.out.values() {
            ts.push_str("\nexport ");
            ts.push_str(d);
            ts.push('\n');
        }
        vec![
            (
                "bundle-manifest.schema.json",
                schema(schemars::schema_for!(BundleManifest)),
            ),
            (
                "runtime.schema.json",
                schema(crate::runtimes::file_schema()),
            ),
            (
                "bridge-init.schema.json",
                schema(schemars::schema_for!(BridgeInit)),
            ),
            ("types.ts", ts),
        ]
    }

    /// Collects the TypeScript declaration of each type visited and of every
    /// type it uses, by name.
    struct Decls<'a> {
        cfg: &'a ts_rs::Config,
        out: BTreeMap<String, String>,
    }

    impl ts_rs::TypeVisitor for Decls<'_> {
        fn visit<T: TS + 'static + ?Sized>(&mut self) {
            if T::output_path().is_none() {
                return;
            }
            let name = T::ident(self.cfg);
            if self.out.contains_key(&name) {
                return;
            }
            self.out.insert(name, T::decl(self.cfg));
            T::visit_dependencies(self);
        }
    }

    #[test]
    fn the_schemas_and_typescript_are_fresh() {
        let dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../embed-runtime/schemas");
        for (name, want) in files() {
            let path = dir.join(name);
            if std::env::var_os("MALEFICIUM_WRITE_TS").is_some() {
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(&path, &want).unwrap();
            }
            let have = std::fs::read_to_string(&path).unwrap_or_default();
            assert!(
                have == want,
                "{} is stale: run MALEFICIUM_WRITE_TS=1 cargo test",
                path.display()
            );
        }
    }
}
