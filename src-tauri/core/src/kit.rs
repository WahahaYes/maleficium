//! The kit modules a build embeds (`embed-runtime/src/kit/`, built by
//! `npm run build:kit`): each one a classic script assigning
//! `globalThis.mkit.<name>`. A bundle stores each module a widget runs once;
//! the reader splices the listed modules into the widget's document at
//! mount.

use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

// `KIT_MODULES_JSON` and `KIT_SOURCES` (build.rs).
include!(concat!(env!("OUT_DIR"), "/kit.rs"));

/// One module: its script and the modules it reads from `mkit`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KitModule {
    pub name: String,
    pub source: String,
    pub deps: Vec<String>,
}

#[derive(Deserialize)]
struct Entry {
    deps: Vec<String>,
}

/// A set of modules, by name.
#[derive(Debug, Default)]
pub struct KitSet {
    modules: BTreeMap<String, KitModule>,
}

impl KitSet {
    /// A set from each module's script and the build's `modules.json`.
    pub fn from_parts(sources: &[(&str, &str)], index: &str) -> Result<KitSet, String> {
        let index: BTreeMap<String, Entry> =
            serde_json::from_str(index).map_err(|e| format!("kit modules.json: {e}"))?;
        let mut modules = BTreeMap::new();
        for (name, source) in sources {
            let entry = index
                .get(*name)
                .ok_or_else(|| format!("kit module `{name}` is not in modules.json"))?;
            let lower = source.to_ascii_lowercase();
            if lower.contains("</script") || lower.contains("<!--") {
                return Err(format!(
                    "kit module `{name}` holds `</script` or `<!--`, which an inline script cannot carry"
                ));
            }
            modules.insert(
                name.to_string(),
                KitModule {
                    name: name.to_string(),
                    source: source.to_string(),
                    deps: entry.deps.clone(),
                },
            );
        }
        if let Some(name) = index.keys().find(|n| !modules.contains_key(*n)) {
            return Err(format!("kit module `{name}` has no script"));
        }
        for m in modules.values() {
            if let Some(d) = m.deps.iter().find(|d| !modules.contains_key(*d)) {
                return Err(format!(
                    "kit module `{}` needs `{d}`, which is not built",
                    m.name
                ));
            }
        }
        Ok(KitSet { modules })
    }

    /// The kit this build embeds.
    pub fn embedded() -> &'static KitSet {
        static SET: OnceLock<KitSet> = OnceLock::new();
        SET.get_or_init(|| {
            KitSet::from_parts(KIT_SOURCES, KIT_MODULES_JSON).unwrap_or_else(|e| panic!("{e}"))
        })
    }

    pub fn get(&self, name: &str) -> Option<&KitModule> {
        self.modules.get(name)
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.modules.keys().map(String::as_str)
    }

    /// What a widget listing `listed` gets, in splice order: each listed
    /// module expanded with its dependencies, dependencies first, each once.
    pub fn resolve(&self, listed: &[String]) -> Result<Vec<&KitModule>, String> {
        fn visit<'a>(
            set: &'a KitSet,
            name: &str,
            path: &mut Vec<String>,
            done: &mut BTreeSet<String>,
            out: &mut Vec<&'a KitModule>,
        ) -> Result<(), String> {
            if done.contains(name) {
                return Ok(());
            }
            let m = set
                .modules
                .get(name)
                .ok_or_else(|| format!("kit module `{name}` is not in this build"))?;
            if path.iter().any(|p| p == name) {
                return Err(format!(
                    "kit modules depend on each other in a cycle at `{name}`"
                ));
            }
            path.push(name.to_string());
            for d in &m.deps {
                visit(set, d, path, done, out)?;
            }
            path.pop();
            done.insert(name.to_string());
            out.push(m);
            Ok(())
        }
        let mut out = Vec::new();
        let mut done = BTreeSet::new();
        for name in listed {
            visit(self, name, &mut Vec::new(), &mut done, &mut out)?;
        }
        Ok(out)
    }
}

/// `doc` with one inline classic script per module ahead of its first
/// script, so the widget's own scripts find `mkit.<name>`: the splice the
/// reader makes at mount (`embed-runtime/reader/reader.js` `splice`), for a
/// document the app runs itself (a poster).
pub fn splice(doc: &str, modules: &[&KitModule]) -> String {
    let tags: String = modules
        .iter()
        .map(|m| format!("<script>{}</script>", m.source))
        .collect();
    let lower = doc.to_ascii_lowercase();
    let at = lower.match_indices("<script").find_map(|(i, _)| {
        lower[i + "<script".len()..]
            .starts_with(|c: char| c == '>' || c.is_ascii_whitespace())
            .then_some(i)
    });
    match at {
        Some(i) => format!("{}{tags}{}", &doc[..i], &doc[i..]),
        None => format!("{doc}{tags}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(deps: &[(&str, &[&str])]) -> KitSet {
        let sources: Vec<(&str, String)> = deps
            .iter()
            .map(|(n, _)| (*n, format!("this.mkit.{n}={{}};")))
            .collect();
        let sources: Vec<(&str, &str)> = sources.iter().map(|(n, s)| (*n, s.as_str())).collect();
        let index: serde_json::Map<String, serde_json::Value> = deps
            .iter()
            .map(|(n, d)| (n.to_string(), serde_json::json!({"deps": d, "bytes": 1})))
            .collect();
        KitSet::from_parts(&sources, &serde_json::Value::Object(index).to_string()).unwrap()
    }

    fn names(set: &KitSet, listed: &[&str]) -> Result<Vec<String>, String> {
        let listed: Vec<String> = listed.iter().map(|s| s.to_string()).collect();
        set.resolve(&listed)
            .map(|m| m.iter().map(|m| m.name.clone()).collect())
    }

    #[test]
    fn a_listing_expands_to_its_modules_dependencies_first_each_once() {
        let s = set(&[
            ("axes", &["scales"]),
            ("legend", &["axes", "scales"]),
            ("scales", &[]),
            ("tooltip", &[]),
        ]);
        for (listed, want) in [
            (vec!["scales"], vec!["scales"]),
            (vec!["axes"], vec!["scales", "axes"]),
            (vec!["legend"], vec!["scales", "axes", "legend"]),
            (
                vec!["tooltip", "legend"],
                vec!["tooltip", "scales", "axes", "legend"],
            ),
            (vec!["axes", "scales", "axes"], vec!["scales", "axes"]),
        ] {
            assert_eq!(names(&s, &listed).unwrap(), want, "{listed:?}");
        }
    }

    #[test]
    fn a_splice_puts_the_modules_in_order_ahead_of_the_first_script() {
        let s = set(&[("axes", &["scales"]), ("scales", &[])]);
        let listed = ["axes".to_string()];
        let m = s.resolve(&listed).unwrap();
        let tags = "<script>this.mkit.scales={};</script><script>this.mkit.axes={};</script>";
        for (doc, want) in [
            (
                "<p>x</p><SCRIPT>own()</SCRIPT>".to_string(),
                format!("<p>x</p>{tags}<SCRIPT>own()</SCRIPT>"),
            ),
            (
                "<scripts-note></scripts-note><script type=x>a</script>".to_string(),
                format!("<scripts-note></scripts-note>{tags}<script type=x>a</script>"),
            ),
            (
                "<p>no script</p>".to_string(),
                format!("<p>no script</p>{tags}"),
            ),
        ] {
            assert_eq!(splice(&doc, &m), want, "{doc}");
        }
    }

    #[test]
    fn a_module_this_build_lacks_or_a_broken_set_is_refused() {
        let s = set(&[("scales", &[])]);
        assert_eq!(
            names(&s, &["axes"]).unwrap_err(),
            "kit module `axes` is not in this build"
        );
        for (sources, index, msg) in [
            (vec![("a", "x")], "{}", "`a` is not in modules.json"),
            (vec![], r#"{"a":{"deps":[]}}"#, "`a` has no script"),
            (
                vec![("a", "x")],
                r#"{"a":{"deps":["b"]}}"#,
                "`a` needs `b`, which is not built",
            ),
            (
                vec![("a", "x</SCRIPT>")],
                r#"{"a":{"deps":[]}}"#,
                "cannot carry",
            ),
        ] {
            let e = KitSet::from_parts(&sources, index).unwrap_err();
            assert!(e.contains(msg), "{e}");
        }
        let cycle = KitSet::from_parts(
            &[("a", "x"), ("b", "y")],
            r#"{"a":{"deps":["b"]},"b":{"deps":["a"]}}"#,
        )
        .unwrap();
        assert!(names(&cycle, &["a"]).unwrap_err().contains("cycle"));
    }

    #[test]
    fn the_embedded_kit_is_a_valid_set_of_known_modules() {
        for n in KitSet::embedded().names() {
            assert!(crate::runtimes::KIT_MODULES.contains(&n), "{n}");
        }
    }
}
