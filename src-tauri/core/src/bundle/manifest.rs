//! The paper bundle manifest (format 2) as types: the exporter builds a
//! [`BundleManifest`] and serializes it, and reading one back refuses
//! unknown keys and values outside its closed sets. Its JSON Schema and
//! TypeScript are generated into `embed-runtime/schemas/`.

use crate::widgets::{Contents, Measure, PdfLink};
use maleficium_events::BundleProfile;
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};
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
    /// Its folder, from the project root. The page is `<folder>/index.html`, a
    /// file of a folder bundle and a document of a single file.
    pub folder: String,
    /// Its options, percent-encoded as `name=value&...`: the fragment of its
    /// page's address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub fragment: Option<String>,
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// The files `embed-runtime/schemas/` holds, by name: the bundle
    /// manifest's JSON Schema, and its TypeScript with every type it uses and
    /// the colour mode the reader page shows.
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
        ts_rs::TypeVisitor::visit::<crate::theme::Mode>(&mut decls);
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
