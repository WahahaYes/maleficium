use super::*;
use crate::widgets::WidgetType;
use std::collections::BTreeSet;

fn names() -> BTreeSet<String> {
    all().iter().map(|b| b.manifest.name.clone()).collect()
}

/// The built-in names plus the two reserved names no package may take.
fn kinds() -> BTreeSet<String> {
    let mut k = names();
    k.extend(["html".to_string(), "custom".to_string()]);
    k
}

#[test]
fn every_embedded_manifest_parses_and_names_its_kind() {
    assert_eq!(all().len(), EMBEDDED.len());
    for b in all() {
        let name = &b.manifest.name;
        assert_eq!(b.reference, format!("{name}@1"));
        assert!(b.manifest.version.starts_with("1."), "{name}");
        let kind = WidgetType::Builtin(b);
        assert_eq!(serde_json::to_value(kind).unwrap(), name.as_str());
        assert_eq!(WidgetType::parse(name), Some(kind));
        assert_eq!(kind.name(), name);
        assert!(b.host.contains("<html"), "{name}: host is not a document");
        assert!(by_ref(b.reference).is_some_and(|x| std::ptr::eq(x, b)));
    }
    assert!(by_ref("stl-viewer@1").is_none());
}

#[test]
fn reserved_names_are_the_registry_html_and_custom() {
    for k in kinds() {
        assert!(crate::runtimes::reserved_name(&k), "{k}");
        assert!(!crate::runtimes::valid_name(&k), "{k}");
    }
    assert!(crate::runtimes::valid_name("stl-viewer"));
}
