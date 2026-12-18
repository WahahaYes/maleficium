use super::*;
use crate::widgets::{WidgetOption, WidgetRect, WidgetType};
use serde_json::json;
use typed_path::Utf8UnixPathBuf;

fn good() -> Value {
    json!({
        "contract": 1,
        "name": "heat",
        "version": "1.2.3",
        "title": "Heat",
        "description": "A grid.",
        "authors": ["A. Author"],
        "license": "MIT",
        "sources": {
            "data": {"primary": true, "required": true, "extensions": ["csv", "tsv"]},
            "labels": {"required": false, "extensions": ["txt"], "maxBytes": 10}
        },
        "options": {
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "scheme": {"type": "string", "enum": ["seq", "div"], "default": "seq"},
                "caption": {"type": "string", "maxLength": 5},
                "rows": {"type": "integer", "minimum": 1, "maximum": 10, "default": 3},
                "gain": {"type": "number", "minimum": -1.5, "maximum": 2.5},
                "grid": {"type": "boolean", "default": false}
            }
        },
        "capabilities": {"webgl": false},
        "vendored": [{
            "name": "tiny-lib",
            "version": "2.0.1",
            "license": "ISC",
            "source": "https://example.org/tiny-lib",
            "files": ["vendor/tiny/tiny.js"],
            "licenseFile": "vendor/tiny/LICENSE"
        }]
    })
}

fn parse(v: &Value) -> Result<RuntimeManifest, String> {
    parse_manifest("heat@1", &v.to_string())
}

fn err(v: Value) -> String {
    parse(&v).unwrap_err()
}

fn with(mut v: Value, path: &[&str], x: Value) -> Value {
    let mut at = &mut v;
    for p in &path[..path.len() - 1] {
        at = at.get_mut(*p).unwrap();
    }
    at.as_object_mut()
        .unwrap()
        .insert(path[path.len() - 1].to_string(), x);
    v
}

fn without(mut v: Value, path: &[&str]) -> Value {
    let mut at = &mut v;
    for p in &path[..path.len() - 1] {
        at = at.get_mut(*p).unwrap();
    }
    at.as_object_mut().unwrap().remove(path[path.len() - 1]);
    v
}

fn package(manifest: &Value) -> BTreeMap<String, Vec<u8>> {
    [
        ("runtime.json", manifest.to_string()),
        ("index.html", "<!doctype html><p>x</p>".to_string()),
        ("vendor/tiny/tiny.js", "var t=1;".to_string()),
        ("vendor/tiny/LICENSE", "ISC licence text".to_string()),
        ("samples/grid.csv", "1,2\n3,4\n".to_string()),
        ("LICENSE", "MIT licence text".to_string()),
    ]
    .into_iter()
    .map(|(p, s)| (p.to_string(), s.into_bytes()))
    .collect()
}

#[test]
fn refs_names_and_reserved_names() {
    for good in [
        "stl-viewer@1",
        "ab@9999",
        "heatmap@12",
        "x2@3",
        "custom-chart@1",
    ] {
        assert!(valid_ref(good), "{good}");
    }
    for bad in [
        "model@1",
        "video@1",
        "table@1",
        "chart@1",
        "html@1",
        "custom@1",
        "m-x@1",
        "maleficium-x@1",
        "maleficiumx@1",
        "x@0",
        "ab@0",
        "ab@10000",
        "ab@01",
        "a@1",
        "Ab@1",
        "1ab@1",
        "ab",
        "ab@",
        "@1",
        "ab@1 ",
        "ab@1.0",
        "ab_c@1",
        &format!("a{}@1", "b".repeat(40)),
    ] {
        assert!(!valid_ref(bad), "{bad}");
    }
    assert_eq!(split_ref("stl-viewer@12"), Some(("stl-viewer", 12)));
    // The .sty refuses the kinds no runtime backs; a built-in's or a video
    // provider's name never reaches its check (it dispatches to its hook).
    let sty = include_str!("../../../../embed-runtime/tex/maleficium-interactive.sty");
    assert!(sty.contains("(?:html|custom|embed)"));
    // The package refuses as option keys exactly the macro's own arguments.
    assert!(
        sty.contains(&format!("\\A(?:{})\\Z", MACRO_KEYS.join("|"))),
        "the .sty's reserved keys are MACRO_KEYS"
    );
    assert!(valid_role("texture") && !valid_role("primary") && !valid_role("a-b"));
    assert!(!valid_role(&"a".repeat(17)) && valid_role(&"a".repeat(16)));
    assert!(valid_option_key("autorotate") && !valid_option_key("auto-rotate"));
    for p in ["index.html", "vendor/a/b.js", "a.b-c_d"] {
        assert!(valid_path(p), "{p}");
    }
    for p in [
        "", "/a", "a/", "a//b", "../a", "a/../b", "./a", "a/.", "a b", "a\\b", "é",
    ] {
        assert!(!valid_path(p), "{p}");
    }
}

#[test]
fn a_good_manifest_parses_with_its_defaults() {
    let m = parse(&good()).unwrap();
    assert_eq!((m.name.as_str(), m.version.as_str()), ("heat", "1.2.3"));
    assert_eq!(m.primary_role(), "data");
    assert_eq!(m.sources["data"].max_bytes, DEFAULT_MAX_BYTES);
    assert_eq!(m.sources["labels"].max_bytes, 10);
    assert!(!m.capabilities.webgl);
    assert!(!m.capabilities.wasm, "contract 1 packages omit wasm");
    assert!(m.is_metadata("runtime.json") && m.is_metadata("samples/a.csv"));
    assert!(m.is_metadata("vendor/tiny/LICENSE") && m.is_metadata("README.md"));
    assert!(!m.is_metadata("vendor/tiny/tiny.js") && !m.is_metadata("index.html"));
    // No options at all is fine.
    assert!(
        parse(&without(good(), &["options"]))
            .unwrap()
            .options
            .is_none()
    );
}

#[test]
fn wasm_capability_parses_true_false_and_defaults_off() {
    assert!(
        parse(&with(good(), &["capabilities", "wasm"], json!(true)))
            .unwrap()
            .capabilities
            .wasm
    );
    assert!(
        !parse(&with(good(), &["capabilities", "wasm"], json!(false)))
            .unwrap()
            .capabilities
            .wasm
    );
    // Contract 1 packages omit the flag: they parse with WASM off.
    assert!(!parse(&good()).unwrap().capabilities.wasm);
    let e = err(with(good(), &["capabilities", "wasm"], json!("yes")));
    assert!(e.contains("invalid type"), "{e}");
}

#[test]
fn every_manifest_rule_has_its_message() {
    let cases: Vec<(Value, &str)> = vec![
        (
            with(good(), &["extra"], json!(1)),
            "runtime.json: unknown field `extra`",
        ),
        (
            with(good(), &["contract"], json!(2)),
            "contract must be 1 or 3, found 2",
        ),
        (
            with(good(), &["contract"], json!("1")),
            "contract must be 1 or 3, found \"1\"",
        ),
        (with(good(), &["kit"], kit()), "`kit` needs contract 3"),
        (
            with(
                good(),
                &["params"],
                json!({"k": {"type": "integer", "default": 1}}),
            ),
            "`params` needs contract 3",
        ),
        (
            with(good(), &["selections"], json!({"pick": {"kind": "keys"}})),
            "`selections` needs contract 3",
        ),
        (
            with(good(), &["extends"], json!("chart@1")),
            "`extends` needs contract 3",
        ),
        (without(good(), &["contract"]), "missing field `contract`"),
        (without(good(), &["vendored"]), "missing field `vendored`"),
        (
            with(good(), &["name"], json!("other")),
            "name `other` does not match its folder",
        ),
        (
            with(good(), &["version"], json!("2.0.0")),
            "version `2.0.0` is not MAJOR.MINOR.PATCH with major 1",
        ),
        (
            with(good(), &["version"], json!("1.0")),
            "is not MAJOR.MINOR.PATCH",
        ),
        (
            with(good(), &["version"], json!("1.01.0")),
            "is not MAJOR.MINOR.PATCH",
        ),
        (with(good(), &["title"], json!("")), "title must be 1 to 80"),
        (
            with(good(), &["title"], json!("x".repeat(81))),
            "title must be 1 to 80",
        ),
        (
            with(good(), &["title"], json!("a\u{7}b")),
            "title must be 1 to 80",
        ),
        (
            with(good(), &["description"], json!("x".repeat(501))),
            "description must be at most 500",
        ),
        (
            with(good(), &["authors"], json!([])),
            "authors must list 1 to 16",
        ),
        (
            with(good(), &["authors"], json!(vec!["a"; 17])),
            "authors must list 1 to 16",
        ),
        (
            with(good(), &["authors"], json!(["x".repeat(101)])),
            "each name must be 1 to 100",
        ),
        (
            with(good(), &["license"], json!("GPL-3.0")),
            "license `GPL-3.0` is not on the allowlist (MIT, MIT-0, BSD-2-Clause, BSD-3-Clause, Apache-2.0, ISC, Zlib, 0BSD, CC0-1.0, Unlicense)",
        ),
        (
            with(good(), &["capabilities", "webgl"], json!("yes")),
            "runtime.json: invalid type",
        ),
        (
            with(good(), &["sources"], json!({})),
            "sources: a runtime with no sources needs contract 3",
        ),
        (
            with(
                good(),
                &["sources", "Bad"],
                json!({"required": false, "extensions": ["a"]}),
            ),
            "sources: `Bad` is not a role name",
        ),
        (
            with(
                good(),
                &["sources", "primary"],
                json!({"required": false, "extensions": ["a"]}),
            ),
            "sources: `primary` is not a role name",
        ),
        (
            with(good(), &["sources", "labels", "primary"], json!(true)),
            "sources: exactly one role must be primary, found 2",
        ),
        (
            with(good(), &["sources", "data", "primary"], json!(false)),
            "sources: exactly one role must be primary, found 0",
        ),
        (
            with(good(), &["sources", "data", "required"], json!(false)),
            "sources: the primary role data must be required",
        ),
        (
            with(good(), &["sources", "data", "extensions"], json!(["CSV"])),
            "sources.data: `CSV` is not a plain extension",
        ),
        (
            with(good(), &["sources", "data", "extensions"], json!([])),
            "sources.data: extensions must list 1 to 16",
        ),
        (
            with(good(), &["sources", "data", "maxBytes"], json!(0)),
            "sources.data: maxBytes must be 1 to 536870912",
        ),
        (
            with(
                good(),
                &["sources", "data", "maxBytes"],
                json!(536870913u64),
            ),
            "maxBytes must be 1 to",
        ),
        (
            with(good(), &["sources", "data", "mimes"], json!(["text/csv"])),
            "unknown field `mimes`",
        ),
        (
            with(good(), &["options", "type"], json!("array")),
            "options: type must be \"object\"",
        ),
        (
            with(good(), &["options", "additionalProperties"], json!(true)),
            "options: additionalProperties must be false",
        ),
        (
            with(
                good(),
                &["options", "properties", "height"],
                json!({"type": "string"}),
            ),
            "options: `height` is not an allowed option name",
        ),
        // A vocabulary key keeps its one meaning.
        (
            with(
                good(),
                &["options", "properties", "scale"],
                json!({"type": "string"}),
            ),
            "options.scale: `scale` is the package's scale option",
        ),
        (
            with(
                good(),
                &["options", "properties", "height"],
                json!({"type": "string"}),
            ),
            "options: `height` is not an allowed option name",
        ),
        (
            with(
                good(),
                &["options", "properties", "Caps"],
                json!({"type": "string"}),
            ),
            "options: `Caps` is not an allowed option name",
        ),
        (
            with(
                good(),
                &["options", "properties", "x"],
                json!({"type": "object"}),
            ),
            "unknown variant `object`",
        ),
        (
            with(
                good(),
                &["options", "properties", "x"],
                json!({"type": "string", "pattern": "."}),
            ),
            "unknown field `pattern`",
        ),
        (
            with(
                good(),
                &["options", "properties", "rows", "enum"],
                json!(["1"]),
            ),
            "options.rows: enum applies to string options only",
        ),
        (
            with(
                good(),
                &["options", "properties", "scheme", "enum"],
                json!([]),
            ),
            "options.scheme: enum must list 1 to 32",
        ),
        (
            with(
                good(),
                &["options", "properties", "scheme", "enum"],
                json!(["a,b", "c"]),
            ),
            "options.scheme: enum value `a,b`",
        ),
        (
            with(
                good(),
                &["options", "properties", "scheme", "enum"],
                json!(["a", "a"]),
            ),
            "options.scheme: enum lists a value twice",
        ),
        (
            with(
                good(),
                &["options", "properties", "caption", "maxLength"],
                json!(0),
            ),
            "options.caption: maxLength must be 1 to 200",
        ),
        (
            with(
                good(),
                &["options", "properties", "caption", "maxLength"],
                json!(201),
            ),
            "options.caption: maxLength must be 1 to 200",
        ),
        (
            with(
                good(),
                &["options", "properties", "grid", "minimum"],
                json!(0),
            ),
            "options.grid: minimum and maximum apply to number",
        ),
        (
            with(
                good(),
                &["options", "properties", "rows", "minimum"],
                json!(11),
            ),
            "options.rows: minimum is above maximum",
        ),
        (
            with(
                good(),
                &["options", "properties", "rows", "minimum"],
                json!(0.5),
            ),
            "whole for an integer",
        ),
        (
            with(
                good(),
                &["options", "properties", "rows", "default"],
                json!(11),
            ),
            "options.rows: default does not validate: option rows=11 is above 10",
        ),
        (
            with(
                good(),
                &["options", "properties", "rows", "default"],
                json!(1.5),
            ),
            "default does not validate: option rows=`1.5` is not an integer",
        ),
        (
            with(
                good(),
                &["options", "properties", "scheme", "default"],
                json!("hot"),
            ),
            "default does not validate: option scheme=hot is not one of seq, div",
        ),
        (
            with(
                good(),
                &["options", "properties", "caption", "default"],
                json!("toolong"),
            ),
            "is longer than 5 characters",
        ),
        (
            with(
                good(),
                &["options", "properties", "grid", "default"],
                json!("false"),
            ),
            "option grid=`false` is not a boolean",
        ),
        (
            with(
                good(),
                &["options", "properties", "caption", "description"],
                json!("x".repeat(201)),
            ),
            "options.caption: description must be at most 200",
        ),
    ];
    for (v, want) in cases {
        let e = err(v);
        assert!(e.starts_with("runtime heat@1: "), "{e}");
        assert!(e.contains(want), "want `{want}` in: {e}");
    }
    let mut big = good();
    let props = big["options"]["properties"].as_object_mut().unwrap();
    for i in 0..30 {
        props.insert(format!("k{i}"), json!({"type": "boolean"}));
    }
    assert!(err(big).contains("options: at most 32 properties"));
    let mut many = good();
    let roles = many["sources"].as_object_mut().unwrap();
    for i in 0..7 {
        roles.insert(
            format!("r{i}"),
            json!({"required": false, "extensions": ["a"]}),
        );
    }
    assert!(err(many).contains("sources: a runtime takes at most 8 roles"));

    // Vendored entries.
    let vend = |field: &str, x: Value| {
        with(good(), &["vendored"], {
            let mut e = good()["vendored"][0].clone();
            e.as_object_mut().unwrap().insert(field.into(), x);
            json!([e])
        })
    };
    for (v, want) in [
        (
            vend("license", json!("GPL-2.0")),
            "vendored tiny-lib: license `GPL-2.0` is not on the allowlist",
        ),
        (
            vend("license", json!("AGPL-3.0-only")),
            "is not on the allowlist",
        ),
        (
            vend("name", json!("Tiny Lib")),
            "vendored `Tiny Lib` is not a plain library name",
        ),
        (
            vend("version", json!("1 0")),
            "vendored tiny-lib: version `1 0` is not plain",
        ),
        (
            vend("source", json!("x".repeat(2049))),
            "source is longer than 2048",
        ),
        (vend("files", json!([])), "files must list 1 to 256"),
        (
            vend("files", json!(["vendor/../index.html"])),
            "path `vendor/../index.html` is not a plain relative path",
        ),
        (
            vend("files", json!(["/etc/passwd"])),
            "path `/etc/passwd` is not a plain relative path",
        ),
        (
            vend("files", json!(["lib/tiny.js"])),
            "vendored tiny-lib: lib/tiny.js is not under vendor/",
        ),
        (
            vend("licenseFile", json!("../LICENSE")),
            "path `../LICENSE` is not a plain relative path",
        ),
        (vend("homepage", json!("x")), "unknown field `homepage`"),
    ] {
        let e = err(v);
        assert!(e.contains(want), "want `{want}` in: {e}");
    }

    // Size and syntax come before anything else.
    let huge = format!("{{\"pad\":\"{}\"}}", "x".repeat(64 * 1024));
    assert_eq!(
        parse_manifest("heat@1", &huge).unwrap_err(),
        "runtime heat@1: runtime.json is larger than 64 KiB"
    );
    assert!(
        parse_manifest("heat@1", "{")
            .unwrap_err()
            .starts_with("runtime heat@1: runtime.json is not valid JSON: ")
    );
}

#[test]
fn a_package_stays_on_contract_1() {
    let v = good();
    for (path, x, msg) in [
        (&["poster"][..], json!("crop"), "poster needs contract 2"),
        (
            &["sources", "labels", "repeat"][..],
            json!(true),
            "sources.labels.repeat needs contract 2",
        ),
        (
            &["sources", "data", "remote"][..],
            json!(true),
            "sources.data.remote needs contract 2",
        ),
        (
            &["options", "properties", "gain", "format"][..],
            json!("scale"),
            "options.gain.format needs contract 2",
        ),
        (
            &["options", "properties", "rows", "pdf"][..],
            json!(true),
            "options.rows.pdf needs contract 2",
        ),
    ] {
        let e = err(with(v.clone(), path, x));
        assert!(e.contains(msg), "{e}");
    }
    assert!(err(with(v, &["contract"], json!(2))).contains("contract must be 1 or 3, found 2"));
}

#[test]
fn a_package_names_each_vendored_licence() {
    let v = good();
    let lib = without(v["vendored"][0].clone(), &["licenseFile"]);
    let e = err(with(v, &["vendored"], json!([lib])));
    assert!(
        e.ends_with("vendored tiny-lib: licenseFile is missing"),
        "{e}"
    );
}

fn kit() -> Value {
    json!({"version": "m-kit@1", "modules": ["controls", "layout"]})
}

fn composable() -> Value {
    let v = with(good(), &["contract"], json!(3));
    let v = with(v, &["kit"], kit());
    let v = with(
        v,
        &["params"],
        json!({"k": {"type": "integer", "default": 3, "minimum": 0, "maximum": 9, "step": 1}}),
    );
    let v = with(
        v,
        &["selections"],
        json!({"pick": {"kind": "keys", "description": "Rows picked."}, "span": {"kind": "interval"}}),
    );
    with(v, &["extends"], json!("chart@1"))
}

#[test]
fn contract_3_adds_kit_params_and_extends() {
    let m = parse(&composable()).unwrap();
    let pin = m.kit.as_ref().unwrap();
    assert_eq!(pin.version, "m-kit@1");
    assert_eq!(pin.modules, ["controls", "layout"]);
    assert_eq!(m.params["k"].default, json!(3));
    assert_eq!(m.params["k"].step, Some(1.0));
    assert_eq!(m.extends.as_deref(), Some("chart@1"));
    assert_eq!(m.selections["pick"].kind, SelectionKind::Keys);
    assert_eq!(m.selections["span"].kind, SelectionKind::Interval);
    let out = serde_json::to_value(&m).unwrap();
    assert_eq!(out["kit"], kit());
    assert_eq!(out["selections"]["span"], json!({"kind": "interval"}));
    assert_eq!(out["extends"], "chart@1");
    // Contract 1 manifests serialize as before: no composable keys.
    let plain = serde_json::to_value(parse(&good()).unwrap()).unwrap();
    for k in ["kit", "params", "selections", "extends"] {
        assert!(plain.get(k).is_none(), "{k}");
    }
    // Contract 3 with none of them is contract 1's manifest.
    let bare = parse(&with(good(), &["contract"], json!(3))).unwrap();
    assert_eq!(bare, parse(&good()).unwrap());
}

#[test]
fn a_contract_3_runtime_may_take_no_sources() {
    let v = with(
        with(good(), &["contract"], json!(3)),
        &["sources"],
        json!({}),
    );
    let m = parse(&v).unwrap();
    assert!(m.sources.is_empty());
    assert_eq!(m.primary_role(), "");
    // A sourceless package needs no samples.
    let files = BTreeMap::from([
        ("runtime.json".to_string(), v.to_string().into_bytes()),
        ("index.html".to_string(), b"<p>x</p>".to_vec()),
        ("vendor/tiny/tiny.js".to_string(), b"x".to_vec()),
        ("vendor/tiny/LICENSE".to_string(), b"x".to_vec()),
    ]);
    assert!(check_package("heat@1", &files).is_ok());
    // Its widget gives no main argument; one that does is told to leave it
    // empty, and a sources= entry names no role.
    assert!(bind(&widget(&[], &[]), &m).is_ok());
    assert_eq!(
        bind(&widget(&[("primary", "g.csv")], &[]), &m).unwrap_err(),
        "widget fig-h: runtime heat@1 takes no sources, so `g.csv` has no role: leave the main argument empty, {}"
    );
    assert_eq!(
        bind(&widget(&[("data", "g.csv")], &[]), &m).unwrap_err(),
        "widget fig-h: runtime heat@1 has no source role `data`"
    );
}

#[test]
fn every_composable_rule_has_its_message() {
    let v = composable();
    let p = |x: Value| with(v.clone(), &["params", "k"], x);
    let cases: Vec<(Value, &str)> = vec![
        (
            with(v.clone(), &["kit", "version"], json!("kit@1")),
            "kit.version `kit@1` is not m-kit@<major>",
        ),
        (
            with(v.clone(), &["kit", "version"], json!("m-kit")),
            "is not m-kit@<major>",
        ),
        (
            with(v.clone(), &["kit", "version"], json!("m-kit@2")),
            "kit.version m-kit@2 is not one this build has (m-kit@1)",
        ),
        (
            with(v.clone(), &["kit", "modules"], json!([])),
            "kit.modules must list 1 to",
        ),
        (
            with(v.clone(), &["kit", "modules"], json!(["charts"])),
            "kit.modules: `charts` is not a kit module",
        ),
        (
            with(v.clone(), &["kit", "modules"], json!(["layout", "layout"])),
            "kit.modules lists `layout` twice",
        ),
        (
            with(v.clone(), &["kit", "extra"], json!(1)),
            "unknown field `extra`",
        ),
        (with(v.clone(), &["kit"], json!("m-kit@1")), "invalid type"),
        (p(json!({"type": "integer"})), "missing field `default`"),
        (
            p(json!({"type": "integer", "default": 1, "format": "scale"})),
            "unknown field `format`",
        ),
        (
            p(json!({"type": "integer", "default": 1, "pdf": true})),
            "unknown field `pdf`",
        ),
        (
            p(json!({"type": "integer", "default": 12, "maximum": 9})),
            "params.k: default does not validate: option k=12 is above 9",
        ),
        (
            p(json!({"type": "string", "default": "a", "minimum": 0})),
            "params.k: minimum and maximum apply to number and integer options only",
        ),
        (
            p(json!({"type": "string", "default": "a", "step": 1})),
            "params.k: step applies to number and integer params only",
        ),
        (
            p(json!({"type": "number", "default": 1, "step": 0})),
            "params.k: step must be above 0",
        ),
        (
            p(json!({"type": "integer", "default": 1, "step": 0.5})),
            "whole for an integer",
        ),
        (
            with(
                v.clone(),
                &["params", "rows"],
                json!({"type": "integer", "default": 1}),
            ),
            "params: `rows` is also an option",
        ),
        (
            with(
                v.clone(),
                &["params", "poster"],
                json!({"type": "integer", "default": 1}),
            ),
            "params: `poster` is not an allowed param name",
        ),
        (
            with(
                v.clone(),
                &["params", "scale"],
                json!({"type": "number", "default": 1}),
            ),
            "params: `scale` is the package's scale option",
        ),
        (
            with(
                v.clone(),
                &["params"],
                Value::Object(
                    (0..17)
                        .map(|i| (format!("p{i}"), json!({"type": "boolean", "default": true})))
                        .collect(),
                ),
            ),
            "params: at most 16 params",
        ),
        (
            with(v.clone(), &["selections", "pick"], json!({"kind": "range"})),
            "unknown variant `range`",
        ),
        (
            with(
                v.clone(),
                &["selections", "pick"],
                json!({"kind": "keys", "field": "id"}),
            ),
            "unknown field `field`",
        ),
        (
            with(v.clone(), &["selections", "k"], json!({"kind": "keys"})),
            "selections: `k` is also a param",
        ),
        (
            with(v.clone(), &["selections", "rows"], json!({"kind": "keys"})),
            "selections: `rows` is also an option",
        ),
        (
            with(v.clone(), &["selections", "bind"], json!({"kind": "keys"})),
            "selections: `bind` is not an allowed selection name",
        ),
        (
            with(
                v.clone(),
                &["selections", "scale"],
                json!({"kind": "interval"}),
            ),
            "selections: `scale` is the package's scale option",
        ),
        (
            with(
                v.clone(),
                &["selections", "pick", "description"],
                json!("x".repeat(201)),
            ),
            "selections.pick: description must be at most 200 characters",
        ),
        (
            with(
                v.clone(),
                &["selections"],
                Value::Object(
                    (0..9)
                        .map(|i| (format!("s{i}"), json!({"kind": "keys"})))
                        .collect(),
                ),
            ),
            "selections: at most 8 selections",
        ),
        (
            with(v.clone(), &["extends"], json!("heat@1")),
            "extends: `heat@1` is not a built-in runtime",
        ),
        (
            with(v.clone(), &["extends"], json!("chart@9")),
            "extends: `chart@9` is not a built-in runtime",
        ),
    ];
    for (v, msg) in cases {
        let e = err(v);
        assert!(e.starts_with("runtime heat@1: "), "{e}");
        assert!(e.contains(msg), "{msg}: {e}");
    }
}

#[test]
fn a_package_runs_contract_3_params() {
    let v = with(
        with(good(), &["contract"], json!(3)),
        &["params"],
        json!({"k": {"type": "boolean", "default": true}}),
    );
    check_package("heat@1", &package(&v)).unwrap();
}

/// A package extending chart@1: its identity, `extends`, and the fields in
/// `more`; files `tooltip.js` (replacing chart@1's), `extra.js` (added) and
/// its licence. Its sample is chart@1's.
fn extender(more: Value) -> BTreeMap<String, Vec<u8>> {
    let mut m = json!({
        "contract": 3, "name": "tip", "version": "1.0.0", "title": "Tip",
        "description": "chart@1 with its own tooltip.", "authors": ["A"],
        "license": "MIT-0", "extends": "chart@1",
    });
    for (k, v) in more.as_object().unwrap() {
        m[k] = v.clone();
    }
    [
        ("runtime.json", m.to_string()),
        (
            "tooltip.js",
            "globalThis.chartTooltip={handler(){},hide(){}};".to_string(),
        ),
        ("extra.js", "var extra=1;".to_string()),
        ("LICENSE", "MIT-0 licence text".to_string()),
    ]
    .into_iter()
    .map(|(p, s)| (p.to_string(), s.into_bytes()))
    .collect()
}

#[test]
fn a_package_extending_a_builtin_runs_as_the_layered_result_and_its_breaks_are_named() {
    let base = crate::builtins::by_ref("chart@1").unwrap();
    let own = extender(json!({}));
    let files = layered("tip@1", &own).unwrap().unwrap();
    // The built-in's files, its own on top: one replaced, one added.
    for p in base.files.keys().filter(|p| p.as_str() != "tooltip.js") {
        assert_eq!(files[p], base.files[p], "{p} is the built-in's");
    }
    assert_eq!(files["tooltip.js"], own["tooltip.js"]);
    assert_eq!(files["extra.js"], own["extra.js"]);
    // The built-in's manifest under its own identity: contract 2's fields
    // inherited with their meaning, and it checks as a package.
    let m = check_package("tip@1", &files).unwrap();
    assert_eq!(
        (m.name.as_str(), m.extends.as_deref()),
        ("tip", Some("chart@1"))
    );
    assert_eq!(m.sources, base.manifest.sources, "spec, and data repeated");
    assert_eq!(m.options, base.manifest.options, "scale, with its format");
    assert_eq!(
        (m.poster, m.kit.clone()),
        (base.manifest.poster, base.manifest.kit.clone())
    );
    assert_eq!(m.vendored, base.manifest.vendored);
    assert!(layered("heat@1", &package(&good())).unwrap().is_none());

    // A field it gives replaces the built-in's whole; vendored adds.
    let tiny = json!([{"name": "tiny", "version": "1.0.0", "license": "ISC",
        "source": "https://example.org/tiny", "files": ["vendor/tiny/tiny.js"],
        "licenseFile": "vendor/tiny/LICENSE"}]);
    let opts = json!({"type": "object", "additionalProperties": false,
        "properties": {"bars": {"type": "integer", "default": 3}}});
    let mut own = extender(json!({"options": opts, "vendored": tiny}));
    own.insert("vendor/tiny/tiny.js".into(), b"var t=1;".to_vec());
    own.insert("vendor/tiny/LICENSE".into(), b"ISC licence text".to_vec());
    let files = layered("tip@1", &own).unwrap().unwrap();
    let m = check_package("tip@1", &files).unwrap();
    let keys: Vec<_> = m
        .options
        .as_ref()
        .unwrap()
        .properties
        .keys()
        .cloned()
        .collect();
    assert_eq!(keys, ["bars"]);
    assert_eq!(m.vendored.len(), base.manifest.vendored.len() + 1);

    // What cannot be layered says why.
    let refused = |more: Value| layered("tip@1", &extender(more)).unwrap_err();
    for (more, why) in [
        (
            json!({"extends": "table@1"}),
            "table@1 cannot be a base: its PDF-only option `pdfrows`",
        ),
        (
            json!({"extends": "video@1"}),
            "video@1 cannot be a base: its remote role `video`",
        ),
        (
            json!({"extends": "nope@1"}),
            "extends: `nope@1` is not a built-in runtime",
        ),
        (
            json!({"poster": "crop"}),
            "poster needs contract 2, which only built-ins use; inherit it from chart@1",
        ),
        (
            json!({"sources": {"spec": {"primary": true, "required": true, "repeat": true, "extensions": ["json"]}}}),
            "sources.spec.repeat needs contract 2",
        ),
        (
            json!({"options": {"type": "object", "properties": {"scale": {"type": "number", "format": "scale"}}}}),
            "options.scale.format needs contract 2",
        ),
        (
            json!({"vendored": [{"name": "tiny", "version": "1", "license": "ISC", "source": "x"}]}),
            "vendored tiny: a library the package adds lists its files and licenseFile",
        ),
    ] {
        let e = refused(more);
        assert!(
            e.starts_with("runtime tip@1: ") && e.contains(why),
            "{why}: {e}"
        );
    }
    let mut no_licence = extender(json!({}));
    let mut m: Value = serde_json::from_slice(&no_licence["runtime.json"]).unwrap();
    m.as_object_mut().unwrap().remove("license");
    no_licence.insert("runtime.json".into(), m.to_string().into_bytes());
    let e = layered("tip@1", &no_licence).unwrap_err();
    assert!(
        e.contains("`license` is missing: a runtime extending chart@1 gives its own"),
        "{e}"
    );
}

fn builtin() -> Value {
    let v = with(good(), &["contract"], json!(2));
    let v = with(v, &["name"], json!("chart"));
    let v = with(v, &["version"], json!("1.0.0"));
    with(
        v,
        &["vendored"],
        json!([{"name": "vega", "version": "6.4.0", "license": "BSD-3-Clause", "source": "npm"}]),
    )
}

fn builtin_err(v: Value) -> String {
    parse_builtin("chart@1", &v.to_string()).unwrap_err()
}

#[test]
fn a_builtin_takes_contract_2_and_a_reserved_name() {
    let v = with(builtin(), &["poster"], json!("crop"));
    let v = with(v, &["sources", "labels", "repeat"], json!(true));
    let v = with(
        v,
        &["options", "properties", "gain", "format"],
        json!("scale"),
    );
    let m = parse_builtin("chart@1", &v.to_string()).unwrap();
    assert_eq!(m.poster, PosterStrategy::Crop);
    assert!(m.sources["labels"].repeat);
    assert_eq!(
        m.options.unwrap().properties["gain"].format,
        Some(OptionFormat::Scale)
    );
    assert_eq!(
        parse_builtin("chart@1", &builtin().to_string())
            .unwrap()
            .poster,
        PosterStrategy::Render
    );
    assert!(parse_manifest("chart@1", &builtin().to_string()).is_err());
    let v = with(with(builtin(), &["contract"], json!(3)), &["kit"], kit());
    let m = parse_builtin("chart@1", &v.to_string()).unwrap();
    assert_eq!(m.kit.unwrap().modules, ["controls", "layout"]);
}

#[test]
fn every_builtin_rule_has_its_message() {
    let v = builtin();
    let cases = [
        (
            with(v.clone(), &["contract"], json!(1)),
            "contract must be 2 or 3, found 1",
        ),
        (
            with(v.clone(), &["sources", "data", "repeat"], json!(true)),
            "the primary role data cannot repeat",
        ),
        (
            with(
                v.clone(),
                &["options", "properties", "caption", "format"],
                json!("scale"),
            ),
            "options.caption: format applies to number options only",
        ),
        (
            with(
                v.clone(),
                &["options", "properties", "gain", "format"],
                json!("camera"),
            ),
            "options.gain: format applies to string options only",
        ),
        (
            with(
                v.clone(),
                &["options", "properties", "poster"],
                json!({"type": "string"}),
            ),
            "`poster` is not an allowed option name",
        ),
        (
            with(
                v.clone(),
                &["vendored"],
                json!([{"name": "vega", "version": "6.4.0", "license": "BSD-3-Clause",
                        "source": "npm", "files": ["vendor/v.js"]}]),
            ),
            "vendored vega: a built-in lists no files",
        ),
        (with(v.clone(), &["kit"], kit()), "`kit` needs contract 3"),
        (
            with(
                with(v, &["contract"], json!(3)),
                &["extends"],
                json!("table@1"),
            ),
            "extends: a built-in extends nothing",
        ),
    ];
    for (v, msg) in cases {
        let e = builtin_err(v);
        assert!(e.starts_with("built-in runtime chart@1: "), "{e}");
        assert!(e.contains(msg), "{msg}: {e}");
    }
}

#[test]
fn every_package_rule_has_its_message() {
    let m = good();
    assert_eq!(check_package("heat@1", &package(&m)).unwrap().name, "heat");
    let drop = |p: &str| {
        let mut f = package(&m);
        f.remove(p);
        check_package("heat@1", &f).unwrap_err()
    };
    assert_eq!(drop("index.html"), "runtime heat@1: index.html is missing");
    assert_eq!(
        drop("runtime.json"),
        "runtime heat@1: runtime.json is missing"
    );
    assert_eq!(
        drop("vendor/tiny/tiny.js"),
        "runtime heat@1: vendored tiny-lib: vendor/tiny/tiny.js is missing"
    );
    assert_eq!(
        drop("vendor/tiny/LICENSE"),
        "runtime heat@1: vendored tiny-lib: vendor/tiny/LICENSE is missing"
    );
    assert_eq!(
        drop("samples/grid.csv"),
        "runtime heat@1: samples/ has no .csv or .tsv file for required role data"
    );
    // A sample of an optional role is not needed; one outside samples/ does not count.
    let mut f = package(&m);
    f.remove("samples/grid.csv");
    f.insert("grid.csv".into(), b"1".to_vec());
    assert!(
        check_package("heat@1", &f)
            .unwrap_err()
            .contains("samples/ has no")
    );
    for hostile in [
        "../escape.js",
        "a//b.js",
        "./x.js",
        "dir/../x.js",
        "sp ace.js",
    ] {
        let mut f = package(&m);
        f.insert(hostile.to_string(), b"x".to_vec());
        assert_eq!(
            check_package("heat@1", &f).unwrap_err(),
            format!("runtime heat@1: path `{hostile}` is not a plain relative path")
        );
    }
    let mut f = package(&m);
    f.insert("runtime.json".into(), vec![b' '; 64 * 1024 + 1]);
    assert_eq!(
        check_package("heat@1", &f).unwrap_err(),
        "runtime heat@1: runtime.json is larger than 64 KiB"
    );
    f.insert("runtime.json".into(), vec![0xff, 0xfe]);
    assert!(
        check_package("heat@1", &f)
            .unwrap_err()
            .starts_with("runtime heat@1: runtime.json is not valid JSON: ")
    );
    // The folder name is the check, so a package copied under another name fails.
    assert_eq!(
        check_package("cold@1", &package(&m)).unwrap_err(),
        "runtime cold@1: name `heat` does not match its folder"
    );
}

fn read_dir(dir: &std::path::Path, prefix: &str, out: &mut BTreeMap<String, Vec<u8>>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let rel = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        if e.file_type().unwrap().is_dir() {
            read_dir(&e.path(), &rel, out);
        } else {
            out.insert(rel, std::fs::read(e.path()).unwrap());
        }
    }
}

/// The documented samples, as lane C ships them.
pub(crate) fn sample(reference: &str) -> BTreeMap<String, Vec<u8>> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../embed-runtime/samples")
        .join(reference);
    let mut out = BTreeMap::new();
    read_dir(&dir, "", &mut out);
    out
}

#[test]
fn every_documented_sample_passes_the_package_check() {
    for r in [
        "heatmap@1",
        "stl-viewer@1",
        "caption-overlay@1",
        "wasm-sum@1",
        "bad-cdn@1",
    ] {
        let m = check_package(r, &sample(r)).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(format!("{}@1", m.name), r);
        assert!(m.vendored.is_empty());
    }
}

fn widget(sources: &[(&str, &str)], options: &[(&str, &str)]) -> Widget {
    Widget {
        id: "fig-h".into(),
        kind: WidgetType::Custom,
        runtime: Some("heat@1".into()),
        label: None,
        figure: None,
        theme: "house".into(),
        poster: Some("p.png".into()),
        sources: sources
            .iter()
            .map(|(r, p)| WidgetSource {
                role: r.to_string(),
                path: Utf8UnixPathBuf::from(p),
            })
            .collect(),
        options: options
            .iter()
            .map(|(k, v)| WidgetOption {
                key: k.to_string(),
                value: v.to_string(),
            })
            .collect(),
        alt: "a".into(),
        page: 1,
        rect: WidgetRect {
            x0: 0.0,
            y0: 0.0,
            x1: 1.0,
            y1: 1.0,
        },
        csp: None,
        plate: None,
        line_width: None,
        binds: Vec::new(),
    }
}

fn manifest() -> RuntimeManifest {
    parse(&good()).unwrap()
}

#[test]
fn bind_maps_the_primary_role_and_checks_every_source() {
    let m = manifest();
    let b = bind(
        &widget(
            &[("primary", "d/grid.CSV"), ("labels", "l.txt")],
            &[("height", "170pt")],
        ),
        &m,
    )
    .unwrap();
    assert_eq!(
        b.sources,
        vec![
            (
                "data".to_string(),
                WidgetSource {
                    role: "data".into(),
                    path: "d/grid.CSV".into()
                }
            ),
            (
                "labels".to_string(),
                WidgetSource {
                    role: "labels".into(),
                    path: "l.txt".into()
                }
            ),
        ]
    );
    let e = |s: &[(&str, &str)]| bind(&widget(s, &[]), &m).unwrap_err();
    assert_eq!(
        e(&[("primary", "g.csv"), ("texture", "t.png")]),
        "widget fig-h: runtime heat@1 has no source role `texture`"
    );
    assert_eq!(
        e(&[
            ("primary", "g.csv"),
            ("labels", "a.txt"),
            ("labels", "b.txt")
        ]),
        "widget fig-h: source role `labels` is given twice"
    );
    // The main argument fills the primary role: the same file again under
    // that role is that source, another file is a second one.
    let same = bind(&widget(&[("primary", "g.csv"), ("data", "g.csv")], &[]), &m).unwrap();
    assert_eq!(same.sources.len(), 1);
    assert_eq!(same.sources[0].0, "data");
    assert_eq!(
        e(&[("primary", "g.csv"), ("data", "h.csv")]),
        "widget fig-h: source role `data` is given twice: the main argument fills it, so leave it out of sources="
    );
    assert_eq!(
        e(&[("data", "h.csv")]),
        "widget fig-h: source role `data` is the main argument: write {h.csv} as the main argument, not in sources="
    );
    assert_eq!(
        e(&[("primary", "g.json")]),
        "widget fig-h: source data: `g.json` has extension `.json`; runtime heat@1 accepts .csv, .tsv"
    );
    assert_eq!(
        e(&[("primary", "noext")]),
        "widget fig-h: source data: `noext` has extension `.`; runtime heat@1 accepts .csv, .tsv"
    );
    assert_eq!(
        e(&[("labels", "a.txt")]),
        "widget fig-h: runtime heat@1 requires source data: give its file as the main argument"
    );
    // Sizes are checked once the exporter has hashed the file.
    let w = widget(&[("primary", "g.csv")], &[]);
    assert!(check_size(&w, &m, "labels", 10).is_ok());
    assert_eq!(
        check_size(&w, &m, "labels", 11).unwrap_err(),
        "widget fig-h: source labels is 11 bytes; runtime heat@1 accepts at most 10"
    );
    assert!(check_size(&w, &m, "data", DEFAULT_MAX_BYTES).is_ok());
    assert!(check_size(&w, &m, "data", DEFAULT_MAX_BYTES + 1).is_err());
}

#[test]
fn bind_types_and_defaults_every_option() {
    let m = manifest();
    let opts = |o: &[(&str, &str)]| bind(&widget(&[("primary", "g.csv")], o), &m);
    let b = opts(&[
        ("height", "170pt"),
        ("width", "300pt"),
        ("rows", "7"),
        ("gain", "-1.25e0"),
        ("caption", "a=b"),
    ])
    .unwrap();
    assert_eq!(
        Value::Object(b.options),
        json!({"rows": 7, "gain": -1.25, "caption": "a=b", "scheme": "seq", "grid": false})
    );
    // Height and width are layout; keys without a default stay out.
    let b = opts(&[]).unwrap();
    assert_eq!(
        Value::Object(b.options),
        json!({"scheme": "seq", "rows": 3, "grid": false})
    );
    let e = |o: &[(&str, &str)]| opts(o).unwrap_err();
    assert_eq!(
        e(&[("color", "red")]),
        "widget fig-h: runtime heat@1 has no option `color`"
    );
    assert_eq!(
        e(&[("rows", "2"), ("rows", "3")]),
        "widget fig-h: option rows is given twice"
    );
    assert_eq!(
        e(&[("rows", "x")]),
        "widget fig-h: option rows=`x` is not an integer"
    );
    assert_eq!(
        e(&[("rows", "1.0")]),
        "widget fig-h: option rows=`1.0` is not an integer"
    );
    assert_eq!(
        e(&[("rows", "007")]),
        "widget fig-h: option rows=`007` is not an integer"
    );
    assert_eq!(
        e(&[("rows", "0")]),
        "widget fig-h: option rows=0 is below 1"
    );
    assert_eq!(
        e(&[("rows", "11")]),
        "widget fig-h: option rows=11 is above 10"
    );
    assert_eq!(
        e(&[("gain", "NaN")]),
        "widget fig-h: option gain=`NaN` is not a number"
    );
    assert_eq!(
        e(&[("gain", "1e999")]),
        "widget fig-h: option gain=`1e999` is not a number"
    );
    assert_eq!(
        e(&[("gain", "3")]),
        "widget fig-h: option gain=3 is above 2.5"
    );
    assert_eq!(
        e(&[("gain", "-2")]),
        "widget fig-h: option gain=-2 is below -1.5"
    );
    assert_eq!(
        e(&[("grid", "yes")]),
        "widget fig-h: option grid=`yes` is not a boolean"
    );
    assert_eq!(
        e(&[("scheme", "hot")]),
        "widget fig-h: option scheme=hot is not one of seq, div"
    );
    assert_eq!(
        e(&[("caption", "sixsix")]),
        "widget fig-h: option caption is longer than 5 characters"
    );
    // Values that would reach markup or style are refused by the grammar
    // (they never reach either: options travel as JSON only).
    for hostile in ["a{b", "}", "x|y", "#f00", "100%", "a\\b", "a\u{1}"] {
        assert_eq!(
            e(&[("caption", hostile)]),
            format!("widget fig-h: option caption=`{hostile}` is not a string")
        );
    }
    let b = opts(&[("grid", "true"), ("gain", "0")]).unwrap();
    assert_eq!(b.options["grid"], json!(true));
    assert_eq!(b.options["gain"], json!(0.0));
}

#[test]
fn a_runtime_without_options_takes_none() {
    let m = parse(&without(good(), &["options"])).unwrap();
    let w = widget(&[("primary", "g.csv")], &[("height", "1pt"), ("rows", "2")]);
    assert_eq!(
        bind(&w, &m).unwrap_err(),
        "widget fig-h: runtime heat@1 has no option `rows`"
    );
    let w = widget(&[("primary", "g.csv")], &[("height", "1pt")]);
    assert!(bind(&w, &m).unwrap().options.is_empty());
}

/// A built-in's widget as its macro records it: roles by name.
fn builtin_widget(kind: &str, sources: &[(&str, &str)], options: &[(&str, &str)]) -> Widget {
    let b = crate::builtins::by_name(kind).unwrap();
    Widget {
        kind: WidgetType::Builtin(b),
        runtime: Some(b.reference.into()),
        ..widget(sources, options)
    }
}

fn bind_builtin(
    kind: &str,
    sources: &[(&str, &str)],
    options: &[(&str, &str)],
) -> Result<Bound, String> {
    let w = builtin_widget(kind, sources, options);
    bind(&w, &crate::builtins::by_name(kind).unwrap().manifest)
}

#[test]
fn a_builtin_binds_through_its_runtime_json() {
    // Roles by name; a repeatable role keys its later files -2, -3.
    let b = bind_builtin(
        "chart",
        &[("spec", "c.vl.json"), ("data", "a.csv"), ("data", "b.tsv")],
        &[("height", "100pt"), ("scale", "2.50")],
    )
    .unwrap();
    let keys: Vec<&str> = b.sources.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys, ["spec", "data", "data-2"]);
    assert_eq!(b.sources[2].1.role, "data");
    // A formatted option takes its canonical form and type.
    assert_eq!(Value::Object(b.options), json!({"scale": 2.5}));
    let b = bind_builtin(
        "model",
        &[("model", "m.glb")],
        &[("background", "FFF"), ("camera", "pos=0,0,5 target=0,0,0")],
    )
    .unwrap();
    assert_eq!(
        Value::Object(b.options),
        json!({"background": "#ffffff", "camera": "1 0 0 0 0 1 0 0 0 0 1 0 0 0 5 1"})
    );
    // PDF-only options are checked, never passed; declared defaults are.
    let b = bind_builtin(
        "table",
        &[("data", "r.csv")],
        &[("pdfrows", "2"), ("sort", "score desc"), ("columns", "a;b")],
    )
    .unwrap();
    assert_eq!(
        Value::Object(b.options),
        json!({"sort": "score desc", "columns": "a;b", "maxrows": 0})
    );
    assert_eq!(
        bind_builtin("table", &[("data", "r.csv")], &[("pdfrows", "x")]).unwrap_err(),
        "widget fig-h: option pdfrows=`x` is not an integer"
    );
    let b = bind_builtin("video", &[("video", "v.mp4")], &[("loop", "true")]).unwrap();
    assert_eq!(
        Value::Object(b.options),
        json!({"loop": true, "muted": false})
    );
}

#[test]
fn a_builtin_refuses_what_its_runtime_json_does_not_declare() {
    let e =
        |kind: &str, s: &[(&str, &str)], o: &[(&str, &str)]| bind_builtin(kind, s, o).unwrap_err();
    assert_eq!(
        e("model", &[("model", "m.glb")], &[("zoom", "2")]),
        "widget fig-h: runtime model@1 has no option `zoom`"
    );
    assert_eq!(
        e("video", &[("video", "v.mp4")], &[("loop", "yes")]),
        "widget fig-h: option loop=`yes` is not a boolean"
    );
    assert_eq!(
        e("model", &[("model", "a.glb"), ("model", "b.glb")], &[]),
        "widget fig-h: source role `model` is given twice: the main argument fills it, so leave it out of sources="
    );
    let same = bind_builtin("model", &[("model", "a.glb"), ("model", "a.glb")], &[]).unwrap();
    assert_eq!(same.sources.len(), 1);
    assert_eq!(
        e("model", &[("primary", "a.glb")], &[]),
        "widget fig-h: runtime model@1 has no source role `primary`"
    );
    assert_eq!(
        e("chart", &[("data", "a.csv")], &[]),
        "widget fig-h: runtime chart@1 requires source spec: give its file as the main argument"
    );
    assert_eq!(
        e(
            "table",
            &[("data", "r.csv")],
            &[("remote", "https://x.org/r.csv")]
        ),
        "widget fig-h: runtime table@1 has no option `remote`"
    );
    // A remote role may come as remote= instead of a local file.
    let b = bind_builtin(
        "video",
        &[],
        &[("remote", "https://x.org/v.mp4"), ("sha256", "ab")],
    )
    .unwrap();
    assert!(b.sources.is_empty());
    assert_eq!(
        e("video", &[], &[]),
        "widget fig-h: runtime video@1 requires source video: give its file as the main argument, or remote= with sha256="
    );
}

#[test]
fn kit_modules_are_the_module_files_under_embed_runtime() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../embed-runtime/src/kit");
    let mut found: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap())
        .filter(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let is_dir = e.path().is_dir();
            !name.contains(".test.") && (is_dir || name.ends_with(".ts"))
        })
        .map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.strip_suffix(".ts").unwrap_or(&name).to_string()
        })
        .collect();
    found.sort();
    let mut listed: Vec<&str> = KIT_MODULES.to_vec();
    listed.sort();
    assert_eq!(listed, found);
}
