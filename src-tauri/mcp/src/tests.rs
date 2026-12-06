//! Tests for the MCP tools: schemas, hints, descriptions and per-tool cases.

use rmcp::handler::server::wrapper::Parameters;
use typed_path::Utf8UnixPath;

use maleficium_core as core;

use crate::Maleficium;
use crate::describe::*;
use crate::params::*;
use crate::tools::*;
use crate::views::*;

/// A latexml-shaped conversion (see core's reflow/article): the fixed
/// HTML the document cases convert instead of running the engine.
const CONVERTED: &str = include_str!("../../core/src/reflow/fixtures/interactive-converted.frag");

/// A converter that hands back fixed HTML.
struct FixedHtml(String);

impl core::reflow::convert::Converter for FixedHtml {
    fn convert(
        &self,
        _cx: &core::Core,
        _main: &std::path::Path,
        _work: &std::path::Path,
    ) -> core::reflow::convert::Conversion {
        core::reflow::convert::Conversion {
            html: Ok(self.0.clone()),
            errors: Vec::new(),
            log: String::new(),
        }
    }
}

/// Every tool call reports an agent event through the shared writer's
/// shape: the call name, its outcome, and actor `agent`.
#[test]
fn tool_calls_log_typed_agent_events() {
    let ok = mcp_event::<()>("search", &Ok(()));
    assert_eq!(ok.actor, maleficium_events::Actor::Agent);
    assert!(matches!(
        ok.event,
        maleficium_events::AppEvent::McpCall { ref tool, ok: true, ref error }
        if tool == "search" && error.is_none()
    ));
    let line = core::eventlog::serialize(&ok);
    let back: maleficium_events::LogLine = serde_json::from_str(&line).unwrap();
    assert_eq!(back.actor, maleficium_events::Actor::Agent);

    let err = mcp_event::<()>(
        "delete",
        &Err("forbidden path (outside project): x".to_string()),
    );
    assert!(matches!(
        err.event,
        maleficium_events::AppEvent::McpCall { ok: false, .. }
    ));
    assert_eq!(err.kind, maleficium_events::EventKind::Error);
}

/// Clients show serverInfo; rmcp's default would name rmcp itself.
#[test]
fn server_names_itself_with_the_app_version() {
    let info = rmcp::ServerHandler::get_info(&Maleficium::default()).server_info;
    assert_eq!(info.name, "maleficium");
    assert_eq!(info.version, env!("CARGO_PKG_VERSION"));
}

/// The MCP tools add nothing to core's confinement: every escape core
/// refuses (and so the desktop command, a direct forward), the tool
/// refuses with the same error.
#[test]
fn the_ui_extension_is_advertised_beside_resources() {
    let caps = rmcp::ServerHandler::get_info(&Maleficium::default()).capabilities;
    assert!(caps.resources.is_some() && caps.tools.is_some());
    let ext = caps.extensions.expect("extensions");
    assert!(ext.contains_key(UI_EXTENSION), "{ext:?}");
}

/// Only the sync tools and paper name a View; the re-render
/// tool is hidden from the model, and paper's own readings
/// (poll, cancel, diagnostics, prechecks, readiness, output, log) stay plain
/// actions so text-only hosts see them as before.
#[test]
fn only_the_view_tools_carry_ui_meta() {
    let tools = Maleficium::tool_router().list_all();
    let ui = |t: &rmcp::model::Tool| {
        t.meta
            .as_ref()
            .and_then(|m| m.get("ui").cloned())
            .map(|v| v.to_string())
    };
    let mut with: Vec<_> = tools
        .iter()
        .filter(|t| ui(t).is_some())
        .map(|t| t.name.to_string())
        .collect();
    with.sort();
    assert_eq!(with, ["paper", "sync_render", "sync_view"]);
    let get = |n: &str| ui(tools.iter().find(|t| t.name == n).unwrap()).unwrap();
    assert!(get("sync_view").contains(SNIPPET_VIEW_URI) && get("sync_view").contains("model"));
    assert_eq!(
        get("sync_render"),
        format!(r#"{{"resourceUri":"{SNIPPET_VIEW_URI}","visibility":["app"]}}"#)
    );
    assert_eq!(
        get("paper"),
        format!(r#"{{"resourceUri":"{COMPILE_VIEW_URI}","visibility":["model","app"]}}"#)
    );
}

/// Grouped `widget` folds the three views of one reading: `list` the
/// widgets, `status` their approval state, `check` one widget. Every
/// action only reads, so the tool stays honestly read-only, and an
/// unknown action names the valid list with a did-you-mean hint. Its
/// failures reach the client as tool errors, never as an empty list.
#[test]
fn widget_validates_per_action() {
    let tools = Maleficium::tool_router().list_all();
    let t = tools.iter().find(|t| t.name == "widget").expect("widget");
    let a = t.annotations.as_ref().expect("annotations");
    assert_eq!(a.read_only_hint, Some(true));
    assert_eq!(a.destructive_hint, Some(false));
    assert_eq!(a.idempotent_hint, Some(true));
    assert_eq!(a.open_world_hint, Some(false));
    assert!(t.output_schema.is_some());
    let schema = serde_json::to_value(&*t.input_schema).unwrap();
    let mut props: Vec<&str> = schema["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    props.sort();
    assert_eq!(props, ["action", "main_rel", "root_id", "widget"]);
    assert_eq!(schema["additionalProperties"], false);
    assert!(
        serde_json::from_value::<WidgetParams>(
            serde_json::json!({"root_id": "r", "action": "list", "main_rel": "m.tex"})
        )
        .is_ok()
    );
    assert!(
        serde_json::from_value::<WidgetParams>(
            serde_json::json!({"root_id": "r", "action": "list", "main_rel": "m.tex", "approve": true})
        )
        .is_err()
    );

    let m = Maleficium::default();
    let list = |widget: Option<&str>| {
        m.widget(Parameters(WidgetParams {
            root_id: "nope".into(),
            action: WidgetAction::List,
            main_rel: "main.tex".into(),
            widget: widget.map(Into::into),
        }))
    };
    let err = list(None).err().expect("an ungranted root fails");
    assert!(!err.is_empty());
    let err = list(Some("w")).err().expect("list rejects a widget");
    assert!(err.contains("takes no `widget`"), "{err}");

    let err = m
        .widget(Parameters(WidgetParams {
            root_id: "nope".into(),
            action: WidgetAction::Status,
            main_rel: "main.tex".into(),
            widget: Some("w".into()),
        }))
        .err()
        .expect("status rejects a widget");
    assert!(err.contains("takes no `widget`"), "{err}");

    let err = m
        .widget(Parameters(WidgetParams {
            root_id: "nope".into(),
            action: WidgetAction::Check,
            main_rel: "main.tex".into(),
            widget: None,
        }))
        .err()
        .expect("check without a widget fails");
    assert!(err.contains("widget"), "{err}");

    let err = serde_json::from_value::<WidgetParams>(serde_json::json!({
        "root_id": "r", "action": "chek", "main_rel": "m.tex", "widget": "w",
    }))
    .expect_err("a near-miss action fails");
    assert!(err.to_string().contains("did you mean `check`?"), "{err}");
    let err = serde_json::from_value::<WidgetParams>(serde_json::json!({
        "root_id": "r", "action": "stats", "main_rel": "m.tex",
    }))
    .expect_err("an unknown action fails");
    assert!(err.to_string().contains("[list, status, check]"), "{err}");
}

/// The structure tool only reads: hosts may call it without
/// confirmation. Its parameters refuse unknown fields, and its
/// failures reach the client as tool errors, never as an empty
/// document. The `document_structure` action reads the conversion; the
/// other actions read the saved files and the index.
#[test]
fn structure_is_a_read_only_tool_with_per_action_params() {
    let tools = Maleficium::tool_router().list_all();
    let t = tools
        .iter()
        .find(|t| t.name == "structure")
        .expect("structure");
    let a = t.annotations.as_ref().expect("annotations");
    assert_eq!(a.read_only_hint, Some(true));
    assert_eq!(a.destructive_hint, Some(false));
    assert_eq!(a.idempotent_hint, Some(true));
    assert_eq!(a.open_world_hint, Some(false));
    assert!(t.output_schema.is_some());
    let schema = serde_json::to_value(&*t.input_schema).unwrap();
    let mut props: Vec<&str> = schema["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    props.sort();
    assert_eq!(
        props,
        [
            "action", "col", "key", "kind", "line", "main_rel", "rel", "root_id"
        ]
    );
    assert_eq!(schema["additionalProperties"], false);
    assert!(
        serde_json::from_value::<StructureParams>(
            serde_json::json!({"root_id": "r", "action": "outline", "rel": "main.tex"})
        )
        .is_ok()
    );
    assert!(
        serde_json::from_value::<StructureParams>(
            serde_json::json!({"root_id": "r", "action": "outline", "rel": "main.tex", "approve": true})
        )
        .is_err()
    );

    let m = Maleficium::default();
    let dir = core::test_scratch::dir("mcp-document");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.tex"), "\\section{Hi}\n").unwrap();
    let root = dunce::canonicalize(&dir).unwrap();
    core::grant_root(&m.cx, "docm", &root.to_string_lossy()).unwrap();
    m.cx.set_converter(std::sync::Arc::new(FixedHtml(CONVERTED.to_string())));
    let d = m
        .structure(Parameters(StructureParams {
            root_id: "docm".into(),
            action: StructureAction::DocumentStructure,
            rel: None,
            main_rel: Some("main.tex".into()),
            kind: None,
            key: None,
            line: None,
            col: None,
        }))
        .expect("a fixed conversion parses")
        .0;
    let StructureOut::Document(d) = d else {
        panic!("document_structure returns its document");
    };
    assert_eq!(d.main, "main.tex");
    assert_eq!(d.sections.len(), 2);
    assert_eq!(d.figures.len(), 4);
    assert_eq!(d.widgets.len(), 5);
    assert_eq!(d.citations.len(), 1);

    let err = m
        .structure(Parameters(StructureParams {
            root_id: "nope".into(),
            action: StructureAction::DocumentStructure,
            rel: None,
            main_rel: Some("main.tex".into()),
            kind: None,
            key: None,
            line: None,
            col: None,
        }))
        .err()
        .expect("an ungranted root fails");
    assert!(!err.is_empty());
}

/// The export split is honest about effects: reading state never writes,
/// writing always can, and neither reaches the network. The read takes a
/// project, a main file and an action, nothing that could approve or
/// fetch; the write has no approval argument either.
#[test]
fn export_read_is_read_only_and_export_write_is_destructive() {
    let tools = Maleficium::tool_router().list_all();
    let t = tools
        .iter()
        .find(|t| t.name == "export_read")
        .expect("export_read");
    let a = t.annotations.as_ref().expect("annotations");
    assert_eq!(a.read_only_hint, Some(true));
    assert_eq!(a.destructive_hint, Some(false));
    assert_eq!(a.idempotent_hint, Some(true));
    assert_eq!(a.open_world_hint, Some(false));
    assert!(t.output_schema.is_some());
    let schema = serde_json::to_value(&*t.input_schema).unwrap();
    let mut props: Vec<&str> = schema["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    props.sort();
    assert_eq!(props, ["action", "main_rel", "root_id"]);
    assert_eq!(schema["additionalProperties"], false);
    assert!(
        serde_json::from_value::<ExportReadParams>(
            serde_json::json!({"root_id": "r", "action": "stamp", "main_rel": "m.tex"})
        )
        .is_ok()
    );
    assert!(
        serde_json::from_value::<ExportReadParams>(
            serde_json::json!({"root_id": "r", "action": "stamp", "main_rel": "m.tex", "dest": "/tmp/x"})
        )
        .is_err()
    );

    let t = tools
        .iter()
        .find(|t| t.name == "export_write")
        .expect("export_write");
    let a = t.annotations.as_ref().expect("annotations");
    assert_eq!(a.read_only_hint, Some(false));
    assert_eq!(a.destructive_hint, Some(true));
    assert_eq!(a.idempotent_hint, Some(true));
    assert_eq!(a.open_world_hint, Some(false));
    assert!(t.output_schema.is_some());

    let schema = serde_json::to_value(&*t.input_schema).unwrap();
    let mut props: Vec<&str> = schema["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    props.sort();
    assert_eq!(
        props,
        [
            "action",
            "dest",
            "main_rel",
            "profile",
            "root_id",
            "size_cap_bytes"
        ]
    );
    assert_eq!(schema["additionalProperties"], false);
}

#[test]
fn export_write_cannot_be_given_an_approval_and_fails_closed() {
    let base = serde_json::json!({
        "root_id": "r", "action": "bundle", "main_rel": "main.tex", "dest": "/tmp/x", "profile": "folder"
    });
    assert!(serde_json::from_value::<ExportWriteParams>(base.clone()).is_ok());
    for extra in [
        "approved_fetch",
        "approve_fetch",
        "approve",
        "fetch",
        "network",
    ] {
        let mut v = base.clone();
        v[extra] = serde_json::json!(["https://media.example.org/clip.mp4"]);
        assert!(
            serde_json::from_value::<ExportWriteParams>(v).is_err(),
            "{extra} must not be accepted"
        );
    }
    let m = Maleficium::default();
    let err = m
        .export_write(Parameters(
            serde_json::from_value::<ExportWriteParams>(base).unwrap(),
        ))
        .err()
        .expect("an ungranted root fails");
    assert!(!err.is_empty());
}

/// Grouped `export_read` validates per action: `stamp` and `status` need
/// `main_rel`, `cancel` takes nothing else, and an unknown action names
/// the valid list with a did-you-mean hint. Nothing is written either
/// way: the stamp of a never-compiled project is null, and cancelling
/// with no conversion running is an error, not silence.
#[test]
fn export_read_validates_per_action() {
    let m = Maleficium::default();
    let dir = core::test_scratch::dir("mcp-export-read");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.tex"), "x").unwrap();
    let root = dunce::canonicalize(&dir).unwrap();
    core::grant_root(&m.cx, "expr", &root.to_string_lossy()).unwrap();

    let read = |action: ExportReadAction, main_rel: Option<&str>| {
        m.export_read(Parameters(ExportReadParams {
            root_id: "expr".into(),
            action,
            main_rel: main_rel.map(Into::into),
        }))
    };
    let stamp = read(ExportReadAction::Stamp, Some("main.tex"))
        .expect("a stamp reads")
        .0;
    let ExportReadOut::Stamp(stamp) = stamp else {
        panic!("stamp returns its stamp");
    };
    assert!(stamp.stamp.is_none());
    let status = read(ExportReadAction::Status, Some("main.tex"))
        .expect("a status reads")
        .0;
    let ExportReadOut::Status(status) = status else {
        panic!("status returns whether a pdf waits");
    };
    assert!(!status.fresh);

    let err = read(ExportReadAction::Stamp, None)
        .err()
        .expect("stamp without a main file fails");
    assert!(err.contains("main_rel"), "{err}");
    let err = read(ExportReadAction::Status, None)
        .err()
        .expect("status without a main file fails");
    assert!(err.contains("main_rel"), "{err}");
    let err = read(ExportReadAction::Cancel, Some("main.tex"))
        .err()
        .expect("cancel rejects a main file");
    assert!(err.contains("takes no `main_rel`"), "{err}");
    let err = m
        .export_read(Parameters(ExportReadParams {
            root_id: "expr".into(),
            action: ExportReadAction::Cancel,
            main_rel: None,
        }))
        .err()
        .expect("cancelling with no conversion running fails");
    assert!(err.contains("no conversion is running"), "{err}");
    assert!(
        m.export_read(Parameters(ExportReadParams {
            root_id: "nope".into(),
            action: ExportReadAction::Stamp,
            main_rel: Some("main.tex".into()),
        }))
        .is_err()
    );

    let err = serde_json::from_value::<ExportReadParams>(serde_json::json!({
        "root_id": "r", "action": "stomp", "main_rel": "m.tex",
    }))
    .expect_err("an unknown action fails");
    assert!(err.to_string().contains("[stamp, status, cancel]"), "{err}");
    let err = serde_json::from_value::<ExportReadParams>(serde_json::json!({
        "root_id": "r", "action": "stats", "main_rel": "m.tex",
    }))
    .expect_err("a near-miss action fails");
    assert!(err.to_string().contains("did you mean `status`?"), "{err}");
}

/// Grouped `export_write` validates per action: each action names the
/// fields it needs and rejects the rest, before touching the project.
/// The destination check lives in one place (the core's): every action
/// that takes a `dest` refuses a path inside the project.
#[test]
fn export_write_validates_per_action_and_refuses_inside_project_dest() {
    let m = Maleficium::default();
    let dir = core::test_scratch::dir("mcp-export-write");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.tex"), "x").unwrap();
    let root = dunce::canonicalize(&dir).unwrap();
    core::grant_root(&m.cx, "expw", &root.to_string_lossy()).unwrap();
    let inside = root.join("inside.zip").to_string_lossy().to_string();

    let write = |params: ExportWriteParams| m.export_write(Parameters(params));
    let base = |action: ExportWriteAction| ExportWriteParams {
        root_id: "expw".into(),
        action,
        main_rel: None,
        dest: None,
        profile: None,
        size_cap_bytes: None,
    };
    let mut pdf = base(ExportWriteAction::Pdf);
    let err = write(pdf.clone()).err().expect("pdf without fields fails");
    assert!(err.contains("main_rel"), "{err}");
    pdf.main_rel = Some("main.tex".into());
    let err = write(pdf.clone())
        .err()
        .expect("pdf without a destination fails");
    assert!(err.contains("dest"), "{err}");
    pdf.dest = Some("/tmp/maleficium-expw-paper.pdf".into());
    pdf.profile = Some(maleficium_events::BundleProfile::Folder);
    let err = write(pdf).err().expect("pdf rejects a profile");
    assert!(
        err.contains("pdf takes only `main_rel` and `dest`"),
        "{err}"
    );

    let mut zip = base(ExportWriteAction::Zip);
    let err = write(zip.clone())
        .err()
        .expect("zip without a destination fails");
    assert!(err.contains("dest"), "{err}");
    zip.dest = Some(inside.clone());
    zip.main_rel = Some("main.tex".into());
    let err = write(zip.clone()).err().expect("zip rejects a main file");
    assert!(err.contains("zip takes only `dest`"), "{err}");
    zip.main_rel = None;
    let err = write(zip).err().expect("an inside-project dest fails");
    assert!(err.contains("inside the project"), "{err}");

    let mut bundle = base(ExportWriteAction::Bundle);
    bundle.main_rel = Some("main.tex".into());
    bundle.dest = Some(inside.clone());
    bundle.profile = Some(maleficium_events::BundleProfile::Folder);
    let err = write(bundle)
        .err()
        .expect("an inside-project bundle dest fails");
    assert!(err.contains("inside the project"), "{err}");

    let mut bundle = base(ExportWriteAction::Bundle);
    bundle.main_rel = Some("main.tex".into());
    bundle.dest = Some("/tmp/maleficium-expw-bundle".into());
    let err = write(bundle).err().expect("bundle without a profile fails");
    assert!(err.contains("profile"), "{err}");

    let mut preview = base(ExportWriteAction::Preview);
    let err = write(preview.clone())
        .err()
        .expect("preview without a main file fails");
    assert!(err.contains("main_rel"), "{err}");
    preview.main_rel = Some("main.tex".into());
    preview.dest = Some("/tmp/maleficium-expw-preview.html".into());
    let err = write(preview).err().expect("preview rejects a dest");
    assert!(err.contains("preview takes only `main_rel`"), "{err}");

    let mut open = base(ExportWriteAction::Open);
    let err = write(open.clone())
        .err()
        .expect("open without a main file fails");
    assert!(err.contains("main_rel"), "{err}");
    open.main_rel = Some("main.tex".into());
    open.size_cap_bytes = Some(1);
    let err = write(open).err().expect("open rejects a size cap");
    assert!(err.contains("open takes only `main_rel`"), "{err}");

    let err = serde_json::from_value::<ExportWriteParams>(serde_json::json!({
        "root_id": "r", "action": "bundel", "main_rel": "m.tex",
        "dest": "/tmp/x", "profile": "folder",
    }))
    .expect_err("a near-miss action fails");
    assert!(err.to_string().contains("did you mean `bundle`?"), "{err}");
}

/// Grouped `runtime_read` stays on its side of the approval boundary:
/// the scaffold writes only to the user library, the validator only
/// reads, and the install (a separate, trust-gated tool) only copies a
/// validated draft into a granted project. None takes a parameter that
/// approves or allows, and an unknown action names the valid list with
/// a did-you-mean hint.
#[test]
fn runtime_read_stays_library_scoped_and_cannot_approve() {
    let tools = Maleficium::tool_router().list_all();
    let t = tools
        .iter()
        .find(|t| t.name == "runtime_read")
        .expect("runtime_read");
    let a = t.annotations.as_ref().expect("annotations");
    assert_eq!(a.read_only_hint, Some(false));
    assert_eq!(a.destructive_hint, Some(false));
    assert_eq!(a.idempotent_hint, Some(false));
    assert_eq!(a.open_world_hint, Some(false));
    assert!(t.output_schema.is_some());
    let schema = serde_json::to_value(&*t.input_schema).unwrap();
    let mut props: Vec<&str> = schema["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    props.sort();
    assert_eq!(
        props,
        [
            "action",
            "dark",
            "extends",
            "kit",
            "name",
            "options",
            "reference",
            "root_id",
            "size"
        ]
    );
    assert_eq!(schema["additionalProperties"], false);

    let t = tools
        .iter()
        .find(|t| t.name == "runtime_install")
        .expect("runtime_install");
    let a = t.annotations.as_ref().expect("annotations");
    assert_eq!(a.read_only_hint, Some(false));
    assert_eq!(a.destructive_hint, Some(true), "replace swaps a copy out");
    assert_eq!(a.idempotent_hint, Some(true));
    assert_eq!(a.open_world_hint, Some(false));
    let schema = serde_json::to_value(&*t.input_schema).unwrap();
    let mut props: Vec<&str> = schema["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    props.sort();
    assert_eq!(props, ["reference", "replace", "root_id"]);
    assert_eq!(schema["additionalProperties"], false);

    assert!(
        serde_json::from_value::<RuntimeReadParams>(
            serde_json::json!({"action": "scaffold", "name": "orbit-view", "extends": "model@1"})
        )
        .is_ok()
    );
    assert!(
        serde_json::from_value::<RuntimeReadParams>(
            serde_json::json!({"action": "validate", "reference": "orbit-view@1"})
        )
        .is_ok()
    );
    for extra in ["approve", "allow", "decide", "digest", "revoke", "mode"] {
        let mut v = serde_json::json!({"action": "scaffold", "name": "orbit-view"});
        v[extra] = serde_json::json!(true);
        assert!(
            serde_json::from_value::<RuntimeReadParams>(v).is_err(),
            "{extra}"
        );
        let mut v = serde_json::json!({"action": "validate", "reference": "orbit-view@1"});
        v[extra] = serde_json::json!(true);
        assert!(
            serde_json::from_value::<RuntimeReadParams>(v).is_err(),
            "{extra}"
        );
        let mut v = serde_json::json!({"root_id": "r", "reference": "orbit-view@1"});
        v[extra] = serde_json::json!(true);
        assert!(
            serde_json::from_value::<RuntimeInstallParams>(v).is_err(),
            "{extra}"
        );
    }
    let m = Maleficium::default();
    assert!(
        m.runtime_read(Parameters(
            serde_json::from_value(serde_json::json!({"action": "scaffold", "name": "nope!"}))
                .unwrap()
        ))
        .is_err()
    );
    // An ungranted project: nothing to install into.
    assert!(
        m.runtime_install(Parameters(
            serde_json::from_value(
                serde_json::json!({"root_id": "nope", "reference": "orbit-view@1"})
            )
            .unwrap()
        ))
        .is_err()
    );

    let err = serde_json::from_value::<RuntimeReadParams>(serde_json::json!({
        "action": "validat", "reference": "orbit-view@1",
    }))
    .expect_err("a near-miss action fails");
    assert!(
        err.to_string().contains("did you mean `validate`?"),
        "{err}"
    );

    // Per-action extras die in the handler, on an ungranted root or the
    // library: nothing is touched to learn the fields do not belong.
    let err = m
        .runtime_read(Parameters(RuntimeReadParams {
            action: RuntimeReadAction::Scaffold,
            name: None,
            extends: None,
            reference: Some("orbit-view@1".into()),
            root_id: None,
            kit: None,
            options: None,
            size: None,
            dark: None,
        }))
        .expect_err("scaffold rejects a reference");
    assert!(err.contains("scaffold takes only"), "{err}");
    let err = m
        .runtime_read(Parameters(RuntimeReadParams {
            action: RuntimeReadAction::Validate,
            name: Some("orbit-view".into()),
            extends: None,
            reference: Some("orbit-view@1".into()),
            root_id: None,
            kit: None,
            options: None,
            size: None,
            dark: None,
        }))
        .expect_err("validate rejects a name");
    assert!(err.contains("validate takes only"), "{err}");

    // render reads a package and draws it; it scaffolds nothing, and
    // scaffold and validate take none of its drawing fields.
    let call = |v: serde_json::Value| {
        m.runtime_read(Parameters(serde_json::from_value(v).unwrap()))
            .expect_err("refused")
    };
    let err =
        call(serde_json::json!({"action": "render", "reference": "orbit-view@1", "name": "x"}));
    assert!(err.contains("render takes"), "{err}");
    let err = call(serde_json::json!({"action": "render"}));
    assert!(err.contains("render requires `reference`"), "{err}");
    let err =
        call(serde_json::json!({"action": "render", "reference": "nope@1", "root_id": "nope"}));
    assert!(!err.is_empty());
    let err =
        call(serde_json::json!({"action": "scaffold", "name": "orbit-view", "size": "10x10"}));
    assert!(err.contains("scaffold takes only"), "{err}");
    let err =
        call(serde_json::json!({"action": "validate", "reference": "orbit-view@1", "dark": true}));
    assert!(err.contains("validate takes only"), "{err}");
}

/// The presence tool reads windows but can prompt the user, so it is
/// honestly non-idempotent and non-read-only. Its parameters refuse
/// unknown fields, `windows` takes nothing, and `request_open` names a
/// folder, a file, a window and a wait. (Not called here: a live app on
/// this machine would show the prompt.)
#[test]
fn presence_windows_reads_and_request_open_only_asks() {
    let tools = Maleficium::tool_router().list_all();
    let t = tools
        .iter()
        .find(|t| t.name == "presence")
        .expect("presence");
    let a = t.annotations.as_ref().expect("annotations");
    assert_eq!(a.read_only_hint, Some(false));
    assert_eq!(a.destructive_hint, Some(false));
    assert_eq!(a.idempotent_hint, Some(false));
    assert_eq!(a.open_world_hint, Some(false));
    assert!(t.output_schema.is_some());
    let schema = serde_json::to_value(&*t.input_schema).unwrap();
    let mut props: Vec<&str> = schema["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    props.sort();
    assert_eq!(props, ["action", "file", "pid", "project", "wait_ms"]);
    assert_eq!(schema["additionalProperties"], false);
    assert!(
        serde_json::from_value::<PresenceParams>(
            serde_json::json!({"action": "windows", "open": true})
        )
        .is_err()
    );
    for extra in ["force", "focus", "skip_prompt", "open"] {
        let mut v = serde_json::json!({"action": "request_open", "project": "/p"});
        v[extra] = serde_json::json!(true);
        assert!(
            serde_json::from_value::<PresenceParams>(v).is_err(),
            "{extra}"
        );
    }
    let out = Maleficium::default()
        .presence(Parameters(PresenceParams {
            action: PresenceAction::Windows,
            project: None,
            file: None,
            pid: None,
            wait_ms: None,
        }))
        .unwrap();
    let PresenceOut::Windows(out) = out.0 else {
        panic!("windows returns its windows");
    };
    assert!(!out.hint.is_empty());

    let m = Maleficium::default();
    let err = m
        .presence(Parameters(PresenceParams {
            action: PresenceAction::Windows,
            project: Some("/p".into()),
            file: None,
            pid: None,
            wait_ms: None,
        }))
        .err()
        .expect("windows rejects a project");
    assert!(err.contains("takes no `project`"), "{err}");
    let err = m
        .presence(Parameters(PresenceParams {
            action: PresenceAction::RequestOpen,
            project: None,
            file: None,
            pid: None,
            wait_ms: None,
        }))
        .err()
        .expect("request_open without a project fails");
    assert!(err.contains("project"), "{err}");

    let err = serde_json::from_value::<PresenceParams>(serde_json::json!({
        "action": "windowz",
    }))
    .expect_err("a near-miss action fails");
    assert!(err.to_string().contains("did you mean `windows`?"), "{err}");
}

/// The approval boundary: no tool approves, revokes or switches
/// auto-approval. No tool is named for it, no tool takes a parameter
/// for it (and the approval tools refuse unknown fields), and this
/// crate never calls the core's user-action functions.
#[test]
fn no_tool_can_approve_revoke_or_change_auto_approval() {
    let tools = Maleficium::tool_router().list_all();
    let banned = ["approv", "revok", "auto", "mode", "trust", "allow"];
    for t in &tools {
        let name = t.name.to_lowercase();
        assert!(!banned.iter().any(|b| name.contains(b)), "tool {name}");
        let schema = serde_json::to_value(&*t.input_schema).unwrap();
        let props = schema["properties"]
            .as_object()
            .cloned()
            .unwrap_or_default();
        for key in props.keys() {
            let k = key.to_lowercase();
            assert!(
                !banned.iter().any(|b| k.contains(b)),
                "tool {name} takes `{key}`"
            );
        }
    }
    let t = tools.iter().find(|t| t.name == "widget").expect("widget");
    let a = t.annotations.as_ref().expect("annotations");
    assert_eq!(a.read_only_hint, Some(true), "widget");
    assert_eq!(a.open_world_hint, Some(false), "widget");
    let schema = serde_json::to_value(&*t.input_schema).unwrap();
    assert_eq!(schema["additionalProperties"], false, "widget");
    // Every output schema is an object, so `opencode mcp list` accepts the server.
    for t in &tools {
        if let Some(out) = t.output_schema.as_ref() {
            let schema = serde_json::to_value(&**out).unwrap();
            assert_eq!(schema["type"], "object", "tool {}", t.name);
        }
    }
    let base = serde_json::json!({"root_id": "r", "action": "check", "main_rel": "main.tex", "widget": "w"});
    assert!(serde_json::from_value::<WidgetParams>(base.clone()).is_ok());
    for extra in [
        "approve",
        "approved",
        "auto_approve",
        "digest",
        "revoke",
        "mode",
    ] {
        let mut v = base.clone();
        v[extra] = serde_json::json!(true);
        assert!(
            serde_json::from_value::<WidgetParams>(v).is_err(),
            "{extra}"
        );
        let mut v = serde_json::json!({"root_id": "r", "action": "status", "main_rel": "main.tex"});
        v[extra] = serde_json::json!(true);
        assert!(
            serde_json::from_value::<WidgetParams>(v).is_err(),
            "{extra}"
        );
    }
    let src = include_str!("lib.rs");
    for f in [
        "approve",
        "approve_at",
        "revoke",
        "revoke_at",
        "set_auto_approve",
        "set_auto_at",
        "decide_runtime",
        "decide_runtime_at",
        "review_runtime",
        "review_runtime_at",
    ] {
        let call = format!("widget_approval::{f}(");
        assert!(!src.contains(&call), "the MCP crate calls {call}");
    }
}

/// A widget nobody approved is a normal result naming what the user
/// must do, never a tool error; a first-party one is an error.
#[test]
fn widget_check_action_returns_approval_required_as_a_normal_result() {
    let m = Maleficium::default();
    let dir = core::test_scratch::dir("mcp-approval");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("widgets/demo")).unwrap();
    std::fs::write(dir.join("main.tex"), "x").unwrap();
    std::fs::write(dir.join("widgets/demo/index.html"), "<p>demo</p>").unwrap();
    let root = dunce::canonicalize(&dir).unwrap();
    core::grant_root(&m.cx, "ap", &root.to_string_lossy()).unwrap();
    let o = core::outputs::outputs_of(&m.cx, "ap", Utf8UnixPath::new("main.tex")).unwrap();
    std::fs::create_dir_all(&o.outdir).unwrap();
    std::fs::write(
        o.outdir.join(&o.pdf_name),
        include_bytes!("../../core/testdata/interactive/main.pdf"),
    )
    .unwrap();
    std::fs::write(
        o.outdir.join("main.mfw"),
        include_str!("../../core/testdata/interactive/main.mfw"),
    )
    .unwrap();
    let p = |widget: &str| {
        Parameters(WidgetParams {
            root_id: "ap".into(),
            action: WidgetAction::Check,
            main_rel: "main.tex".into(),
            widget: Some(widget.into()),
        })
    };
    let r = m.widget(p("fig-demo")).expect("a normal result").0;
    let WidgetOut::Checked(r) = r else {
        panic!("check returns whether the widget may run");
    };
    let v = serde_json::to_value(&r).unwrap();
    assert_eq!(v["status"], "approval_required", "{v}");
    assert_eq!(v["widget"], "fig-demo");
    assert_eq!(v["path"], "widgets/demo");
    assert_eq!(v["cause"], "never_approved");
    assert_eq!(v["digest"].as_str().unwrap().len(), 64);
    assert!(v["userAction"].as_str().unwrap().contains("View > Widgets"));
    assert!(m.widget(p("fig-mesh")).is_err());
    assert!(m.widget(p("nope")).is_err());
    let s = m
        .widget(Parameters(WidgetParams {
            root_id: "ap".into(),
            action: WidgetAction::Status,
            main_rel: "main.tex".into(),
            widget: None,
        }))
        .expect("status")
        .0;
    let WidgetOut::Status(s) = s else {
        panic!("status returns the approval state");
    };
    assert_eq!(s.pending, 1);
    assert_eq!(s.exempt.len(), 4);
    let _ = std::fs::remove_dir_all(&o.outdir);
}

/// Every embedded View is a whole html page that loads nothing from
/// the network (the default Apps CSP would block it anyway).
#[test]
fn every_view_is_a_self_contained_page() {
    assert_eq!(VIEWS.len(), 2);
    for (uri, html) in VIEWS {
        let html = html.trim_start().to_ascii_lowercase();
        assert!(html.starts_with("<!doctype html>"), "{uri}");
        assert!(
            html.len() > 10_000,
            "{uri}: the built View is missing or a stub"
        );
        for external in ["src=\"http", "href=\"http", "@import", "<link "] {
            assert!(!html.contains(external), "{uri}: {external}");
        }
    }
}

/// Each View is served at its versioned URI as an MCP App page with a
/// border and no csp; anything else under ui:// is not found.
#[test]
fn views_are_served_at_their_uris_and_nothing_else() {
    for (uri, html) in VIEWS {
        let served = serde_json::to_value(view_resource(uri).unwrap()).unwrap();
        assert_eq!(served["uri"], *uri);
        assert_eq!(served["mimeType"], UI_MIME);
        assert_eq!(served["text"], *html);
        assert_eq!(
            served["_meta"],
            serde_json::json!({ "ui": { "prefersBorder": true } })
        );
    }
    assert!(COMPILE_VIEW_URI.ends_with("/v1"));
    for unknown in [
        "ui://maleficium/compile/v2",
        "ui://maleficium/compile",
        "ui://maleficium/nope/v1",
        "file:///etc/passwd",
    ] {
        assert!(view_resource(unknown).is_err(), "{unknown}");
    }
}

/// The dashboard's poll reports the phase and downloads it renders.
#[test]
fn progress_follows_phase_and_fetch_signals() {
    use maleficium_structure::{CompilePhase, line_signal};
    let mut p = core::Progress::default();
    for line in [
        "note: downloading article.cls",
        "note: downloading size10.clo",
        "warning: failed to download \"x.sty\"; please check your network connection",
        "note: Running TeX ...",
        "plain text with no signal",
    ] {
        p.note(line_signal(line).as_ref());
    }
    assert_eq!(p.phase, Some(CompilePhase::Tex));
    assert_eq!((p.fetched, p.fetch_failed), (2, 1));
    let json = serde_json::to_value(&p).unwrap();
    assert_eq!(json["phase"], "tex");
    assert!(json.get("detail").is_none(), "{json}");
}

#[test]
fn sync_view_takes_exactly_one_target() {
    let p = |tex_rel: Option<&str>, line, label: Option<&str>, page| SyncViewParams {
        root_id: "r".into(),
        action: SyncViewAction::Snippet,
        main_rel: "main.tex".into(),
        tex_rel: tex_rel.map(Into::into),
        line,
        label: label.map(Into::into),
        page,
        x: None,
        y: None,
        with_image: None,
    };
    assert!(p(Some("a.tex"), Some(3), None, None).target().is_ok());
    assert!(p(None, None, Some("fig:x"), None).target().is_ok());
    assert!(p(None, None, None, Some(2)).target().is_ok());
    for bad in [
        p(None, None, None, None),
        p(Some("a.tex"), None, None, None),
        p(None, Some(3), None, None),
        p(Some("a.tex"), Some(3), Some("fig:x"), None),
        p(None, None, Some("fig:x"), Some(1)),
    ] {
        assert!(bad.target().is_err(), "{bad:?}");
    }
}

#[test]
fn synctex_adapters_reject_identically() {
    let m = Maleficium::default();
    let cx = &m.cx;
    let dir = core::test_scratch::dir("sym");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.tex"), "x").unwrap();
    // Creating symlinks on Windows needs a privilege; there link.tex is
    // simply missing, which must be refused the same way.
    #[cfg(unix)]
    std::os::unix::fs::symlink("/etc/hostname", dir.join("link.tex")).unwrap();
    let canon = dunce::canonicalize(&dir).unwrap();
    core::grant_root(cx, "sym", &canon.to_string_lossy()).unwrap();
    // A compiled output, so tex_rel validation is reached.
    let out = core::main_outputs(&canon.join("main.tex")).unwrap();
    std::fs::create_dir_all(&out.outdir).unwrap();
    std::fs::write(out.outdir.join(&out.pdf_name), "%PDF").unwrap();
    let cases: &[(&str, &str, &str)] = &[
        ("sym", "../x.tex", "main.tex"),
        ("sym", "/etc/hostname", "main.tex"),
        ("sym", "a\0b.tex", "main.tex"),
        ("sym", "", "main.tex"),
        ("sym", "link.tex", "main.tex"),
        ("sym", "main.tex", "../x.tex"),
        ("sym", "main.tex", "link.tex"),
        ("sym", "main.tex", "missing.tex"),
        ("nope", "main.tex", "main.tex"),
        ("bad id!", "main.tex", "main.tex"),
    ];
    for (root_id, main_rel, tex_rel) in cases {
        let main_rel = main_rel.to_string();
        let desktop = core::forward(
            cx,
            root_id,
            Utf8UnixPath::new(&main_rel),
            Utf8UnixPath::new(tex_rel),
            1,
        );
        let base = SyncViewParams {
            root_id: root_id.to_string(),
            action: SyncViewAction::Forward,
            main_rel: main_rel.clone().into(),
            tex_rel: Some(tex_rel.into()),
            line: Some(1),
            label: None,
            page: None,
            x: None,
            y: None,
            with_image: None,
        };
        let mcp = m.sync_view(Parameters(base));
        let err = desktop
            .err()
            .unwrap_or_else(|| panic!("accepted: {:?}", (root_id, &main_rel)));
        assert_eq!(mcp.err(), Some(err));

        let desktop = core::inverse(cx, root_id, Utf8UnixPath::new(&main_rel), 1, 0.0, 0.0);
        let mcp = m.sync_view(Parameters(SyncViewParams {
            root_id: root_id.to_string(),
            action: SyncViewAction::Inverse,
            main_rel: main_rel.clone().into(),
            tex_rel: None,
            line: None,
            label: None,
            page: Some(1),
            x: None,
            y: None,
            with_image: None,
        }));
        assert_eq!(mcp.as_ref().err(), desktop.as_ref().err());
        assert_eq!(
            mcp.ok().map(|r| r.structured_content),
            desktop.ok().map(|d| serde_json::to_value(&d).ok())
        );
    }
    let _ = std::fs::remove_dir_all(&out.outdir);
}

/// m8ven Tool annotations: every registered tool carries all four hints
/// explicitly, so a new tool without them fails here instead of in a rescan.
#[test]
fn every_tool_carries_all_four_hints() {
    for t in Maleficium::tool_router().list_all() {
        let a = t
            .annotations
            .as_ref()
            .unwrap_or_else(|| panic!("tool `{}` lacks annotations", t.name));
        assert!(
            a.read_only_hint.is_some(),
            "tool `{}` lacks read_only_hint",
            t.name
        );
        assert!(
            a.destructive_hint.is_some(),
            "tool `{}` lacks destructive_hint",
            t.name
        );
        assert!(
            a.idempotent_hint.is_some(),
            "tool `{}` lacks idempotent_hint",
            t.name
        );
        assert!(
            a.open_world_hint.is_some(),
            "tool `{}` lacks open_world_hint",
            t.name
        );
    }
}

/// m8ven Test coverage: every registered tool has a case below calling
/// its named handler. The router enumeration fails on any tool without one.
#[test]
fn every_registered_tool_has_a_case_and_runs() {
    let m = Maleficium::default();
    let cx = &m.cx;
    let dir = core::test_scratch::dir("cov");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("main.tex"),
        "\\section{Hi}\\label{sec:hi}\nSee~\\ref{sec:hi}.\n",
    )
    .unwrap();
    let canon = dunce::canonicalize(&dir).unwrap();
    let root = canon.to_string_lossy().to_string();
    core::grant_root(cx, "cov", &root).unwrap();

    let info = m
        .session(Parameters(SessionParams {
            root_id: "cov".into(),
            action: SessionAction::Info,
            root: None,
        }))
        .unwrap();
    assert_eq!(info.0.path, root);

    let grant = m
        .session(Parameters(SessionParams {
            root_id: "cov2".into(),
            action: SessionAction::Grant,
            root: Some(root.clone()),
        }))
        .unwrap();
    assert_eq!(grant.0.path, root);

    let list = m
        .file(Parameters(FileParams {
            root_id: "cov".into(),
            action: FileAction::List,
            rel: None,
        }))
        .unwrap();
    let FileOut::Listing(list) = list.0 else {
        panic!("list returns its entries");
    };
    assert!(list.entries.iter().any(|e| e.name == "main.tex"));

    let read = m
        .file(Parameters(FileParams {
            root_id: "cov".into(),
            action: FileAction::Read,
            rel: Some("main.tex".into()),
        }))
        .unwrap();
    let FileOut::Text(read) = read.0 else {
        panic!("read returns its text");
    };
    assert!(read.text.contains("\\section{Hi}"));

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    // One cluster for the whole compile loop: `start` resolves the main
    // file and returns a job id, `poll`/`cancel` name the job, and the
    // readings name the project and main file. A bad root and an unknown
    // job fail closed; a never-compiled project's diagnostics reports
    // not-compiled.
    let paper = |p: PaperParams| rt.block_on(m.paper(Parameters(p)));
    let base = |action: PaperAction| PaperParams {
        action,
        root_id: None,
        job_id: None,
        main_rel: None,
        networked: None,
        tail_lines: None,
        wait_ms: None,
        max: None,
    };
    let mut start = base(PaperAction::Start);
    start.root_id = Some("nope".into());
    start.main_rel = Some("main.tex".into());
    assert!(paper(start).is_err());

    let mut poll = base(PaperAction::Poll);
    poll.job_id = Some("nope".into());
    poll.wait_ms = Some(0);
    assert!(paper(poll).is_err());

    let mut cancel = base(PaperAction::Cancel);
    cancel.job_id = Some("nope".into());
    assert_eq!(paper(cancel).err(), Some("unknown job: nope".to_string()));

    let mut readiness = base(PaperAction::Readiness);
    readiness.root_id = Some("cov".into());
    assert!(paper(readiness).is_ok());

    let mut output = base(PaperAction::Output);
    output.root_id = Some("cov".into());
    output.main_rel = Some("main.tex".into());
    let stamped = paper(output).unwrap().0;
    let PaperOut::Stamped(stamped) = stamped else {
        panic!("output returns its stamp");
    };
    assert!(stamped.stamp.is_none());

    let mut prechecks = base(PaperAction::Prechecks);
    prechecks.root_id = Some("cov".into());
    prechecks.main_rel = Some("main.tex".into());
    assert!(paper(prechecks).is_ok());

    let mut diagnostics = base(PaperAction::Diagnostics);
    diagnostics.root_id = Some("cov".into());
    diagnostics.main_rel = Some("main.tex".into());
    let diagnosed = paper(diagnostics).unwrap().0;
    let PaperOut::Diagnostics(diagnosed) = diagnosed else {
        panic!("diagnostics returns its record");
    };
    assert!(!diagnosed.compiled);
    assert!(diagnosed.diagnostics.is_empty());

    let mut stray = base(PaperAction::Start);
    stray.job_id = Some("job-1".into());
    let err = paper(stray).err().expect("start rejects a job id");
    assert!(err.contains("takes no `job_id`"), "{err}");

    let pdf_dest = dir.join("out.pdf").to_string_lossy().to_string();
    assert!(
        m.export_write(Parameters(ExportWriteParams {
            root_id: "cov".into(),
            action: ExportWriteAction::Pdf,
            main_rel: Some("main.tex".into()),
            dest: Some(pdf_dest),
            profile: None,
            size_cap_bytes: None,
        }))
        .is_err()
    );

    let zip_parent = core::test_scratch::dir("cov-zip");
    std::fs::create_dir_all(&zip_parent).unwrap();
    let zip_dest = zip_parent.join("sources.zip").to_string_lossy().to_string();
    let zip = m
        .export_write(Parameters(ExportWriteParams {
            root_id: "cov".into(),
            action: ExportWriteAction::Zip,
            main_rel: None,
            dest: Some(zip_dest.clone()),
            profile: None,
            size_cap_bytes: None,
        }))
        .unwrap();
    let ExportWriteOut::Exported(zip) = zip.0 else {
        panic!("zip returns what it wrote");
    };
    assert!(zip.files.iter().any(|f| f.as_str() == "main.tex"));
    assert!(std::path::Path::new(&zip_dest).is_file());

    let stamp = m
        .export_read(Parameters(ExportReadParams {
            root_id: "cov".into(),
            action: ExportReadAction::Stamp,
            main_rel: Some("main.tex".into()),
        }))
        .unwrap();
    let ExportReadOut::Stamp(stamp) = stamp.0 else {
        panic!("stamp returns its stamp");
    };
    assert!(stamp.stamp.is_none());
    let status = m
        .export_read(Parameters(ExportReadParams {
            root_id: "cov".into(),
            action: ExportReadAction::Status,
            main_rel: Some("main.tex".into()),
        }))
        .unwrap();
    assert!(matches!(status.0, ExportReadOut::Status(ref s) if !s.fresh));
    assert!(
        m.export_read(Parameters(ExportReadParams {
            root_id: "cov".into(),
            action: ExportReadAction::Cancel,
            main_rel: None,
        }))
        .is_err()
    );

    let listed = m
        .scaffold(Parameters(ScaffoldParams {
            action: ScaffoldAction::List,
            template: None,
            parent_dir: None,
            name: None,
            root_id: None,
            main_rel: None,
        }))
        .unwrap();
    let ScaffoldOut::List(listed) = listed.0 else {
        panic!("list returns its templates");
    };
    assert!(!listed.templates.is_empty());

    let tpl_parent = core::test_scratch::dir("cov-tpl");
    std::fs::create_dir_all(&tpl_parent).unwrap();
    let created = m
        .scaffold(Parameters(ScaffoldParams {
            action: ScaffoldAction::Create,
            template: Some("welcome".into()),
            parent_dir: Some(tpl_parent.to_string_lossy().to_string()),
            name: Some("proj1".into()),
            root_id: None,
            main_rel: None,
        }))
        .unwrap();
    let ScaffoldOut::Created(created) = created.0 else {
        panic!("create returns its project");
    };
    assert!(
        std::path::Path::new(&created.root)
            .join(created.main.as_str())
            .is_file()
    );

    // The sync_view actions fail like the core's on a never-compiled project.
    let view = |action: SyncViewAction| {
        let mut p = SyncViewParams {
            root_id: "cov".into(),
            action,
            main_rel: "main.tex".into(),
            tex_rel: None,
            line: None,
            label: None,
            page: None,
            x: None,
            y: None,
            with_image: None,
        };
        match action {
            SyncViewAction::Forward => {
                p.tex_rel = Some("main.tex".into());
                p.line = Some(1);
            }
            SyncViewAction::Inverse | SyncViewAction::Snippet => {
                p.page = Some(1);
            }
        }
        m.sync_view(Parameters(p))
    };
    // Never compiled: every view action fails like the core's.
    assert!(view(SyncViewAction::Forward).is_err());
    assert!(view(SyncViewAction::Inverse).is_err());
    assert!(view(SyncViewAction::Snippet).is_err());

    assert!(
        m.sync_render(Parameters(SyncRenderParams {
            root_id: "cov".into(),
            action: SyncRenderAction::Render,
            main_rel: "main.tex".into(),
            page: 1,
            region: None,
            scale: None,
        }))
        .is_err()
    );

    std::fs::write(dir.join("victim.txt"), "bye").unwrap();
    let unconfirmed = m.file_mutate(Parameters(FileMutateParams {
        root_id: "cov".into(),
        action: FileMutateAction::Delete,
        rel: Some("victim.txt".into()),
        confirm: None,
        trash_path: None,
    }));
    assert!(unconfirmed.err().unwrap().contains("victim.txt"));
    let abs = canon.join("victim.txt").to_string_lossy().to_string();
    let trashed = m
        .file_mutate(Parameters(FileMutateParams {
            root_id: "cov".into(),
            action: FileMutateAction::Delete,
            rel: Some("victim.txt".into()),
            confirm: Some(abs),
            trash_path: None,
        }))
        .unwrap();
    let FileMutateOut::Deleted(trashed) = trashed.0 else {
        panic!("delete returns its trash path");
    };
    assert!(!canon.join("victim.txt").exists());

    let restored = m
        .file_mutate(Parameters(FileMutateParams {
            root_id: "cov".into(),
            action: FileMutateAction::Undo,
            rel: None,
            confirm: None,
            trash_path: Some(trashed.trash_path),
        }))
        .unwrap();
    let FileMutateOut::Restored(restored) = restored.0 else {
        panic!("undo returns its restored path");
    };
    assert!(restored.path.ends_with("victim.txt"));
    assert_eq!(
        std::fs::read_to_string(canon.join("victim.txt")).unwrap(),
        "bye"
    );

    // The engine log tail reads through `paper log` with the same core
    // call: never compiled, the shard is missing and it fails closed.
    let mut log = base(PaperAction::Log);
    log.root_id = Some("cov".into());
    log.main_rel = Some("main.tex".into());
    assert!(paper(log).is_err());

    let structure = |action: StructureAction| {
        let mut p = StructureParams {
            root_id: "cov".into(),
            action,
            rel: None,
            main_rel: None,
            kind: None,
            key: None,
            line: None,
            col: None,
        };
        match action {
            StructureAction::Outline => p.rel = Some("main.tex".into()),
            StructureAction::Definition => {
                p.kind = Some(maleficium_index::definition::RefKind::Label);
                p.key = Some("sec:hi".into());
            }
            _ => p.main_rel = Some("main.tex".into()),
        }
        m.structure(Parameters(p))
    };
    assert!(structure(StructureAction::Outline).is_ok());
    assert!(structure(StructureAction::FileGraph).is_ok());
    assert!(structure(StructureAction::LabelsRefs).is_ok());
    assert!(structure(StructureAction::Citations).is_ok());
    m.cx.set_converter(std::sync::Arc::new(FixedHtml(CONVERTED.to_string())));
    let doc = structure(StructureAction::DocumentStructure).unwrap();
    let StructureOut::Document(doc) = doc.0 else {
        panic!("document_structure returns its document");
    };
    assert_eq!(doc.sections.len(), 2);
    assert_eq!(doc.widgets.len(), 5);
    let defined = structure(StructureAction::Definition).unwrap();
    assert!(matches!(defined.0, StructureOut::Definition(ref d) if d.lookup.is_some()));

    let search = m
        .search(Parameters(SearchParams {
            root_id: "cov".into(),
            action: SearchAction::Search,
            pattern: Some("section".into()),
            query: None,
            regex: None,
            case_sensitive: None,
            whole_word: None,
            main_rel: None,
            max: None,
        }))
        .unwrap();
    assert!(matches!(search.0, SearchOut::Hits(ref r) if r.hits >= 1));

    let preview = m
        .replace(Parameters(ReplaceParams {
            root_id: "cov".into(),
            action: ReplaceAction::Preview,
            pattern: Some("Hi".into()),
            replacement: Some("Hello".into()),
            regex: None,
            case_sensitive: None,
            whole_word: None,
            main_rel: None,
            token: None,
            batch: None,
        }))
        .unwrap();
    let ReplaceOut::Preview(plan) = preview.0 else {
        panic!("preview must return its plan");
    };
    assert_eq!(plan.replacements, 3);
    let applied = m
        .replace(Parameters(ReplaceParams {
            root_id: "cov".into(),
            action: ReplaceAction::Apply,
            pattern: None,
            replacement: None,
            regex: None,
            case_sensitive: None,
            whole_word: None,
            main_rel: None,
            token: Some(plan.token),
            batch: None,
        }))
        .unwrap();
    let ReplaceOut::Applied(done) = applied.0 else {
        panic!("apply must return what it wrote");
    };
    assert!(done.written.iter().any(|w| w.as_str() == "main.tex"));
    assert!(
        std::fs::read_to_string(canon.join("main.tex"))
            .unwrap()
            .contains("Hello")
    );
    let undone = m
        .replace(Parameters(ReplaceParams {
            root_id: "cov".into(),
            action: ReplaceAction::Undo,
            pattern: None,
            replacement: None,
            regex: None,
            case_sensitive: None,
            whole_word: None,
            main_rel: None,
            token: None,
            batch: Some(done.batch),
        }))
        .unwrap();
    let ReplaceOut::Undone(restored) = undone.0 else {
        panic!("undo must return what it restored");
    };
    assert!(restored.restored.iter().any(|f| f.rel == "main.tex"));
    assert!(
        std::fs::read_to_string(canon.join("main.tex"))
            .unwrap()
            .contains("\\section{Hi}")
    );

    let found = m
        .search(Parameters(SearchParams {
            root_id: "cov".into(),
            action: SearchAction::FindFiles,
            pattern: None,
            query: Some("main".into()),
            regex: None,
            case_sensitive: None,
            whole_word: None,
            main_rel: None,
            max: None,
        }))
        .unwrap();
    assert!(matches!(found.0, SearchOut::Files(ref f) if !f.files.is_empty()));

    // Never compiled: the `paper` diagnostics reading reports not-compiled.
    let mut diag = base(PaperAction::Diagnostics);
    diag.root_id = Some("cov".into());
    diag.main_rel = Some("main.tex".into());
    let diagnosed = paper(diag).unwrap().0;
    let PaperOut::Diagnostics(diagnosed) = diagnosed else {
        panic!("diagnostics returns its record");
    };
    assert!(!diagnosed.compiled);
    assert!(diagnosed.diagnostics.is_empty());

    // Never compiled: the widget actions fail closed, none returns an empty list.
    let widget = |action: WidgetAction, widget: Option<&str>| {
        m.widget(Parameters(WidgetParams {
            root_id: "cov".into(),
            action,
            main_rel: "main.tex".into(),
            widget: widget.map(Into::into),
        }))
    };
    assert!(widget(WidgetAction::List, None).is_err());
    assert!(widget(WidgetAction::Status, None).is_err());
    assert!(widget(WidgetAction::Check, Some("w")).is_err());
    assert!(
        m.export_write(Parameters(ExportWriteParams {
            root_id: "cov".into(),
            action: ExportWriteAction::Preview,
            main_rel: Some("main.tex".into()),
            dest: None,
            profile: None,
            size_cap_bytes: None,
        }))
        .is_err()
    );
    assert!(
        m.export_write(Parameters(ExportWriteParams {
            root_id: "cov".into(),
            action: ExportWriteAction::Bundle,
            main_rel: Some("main.tex".into()),
            dest: Some("/tmp/maleficium-cov-bundle".into()),
            profile: Some(maleficium_events::BundleProfile::Folder),
            size_cap_bytes: None,
        }))
        .is_err()
    );

    // The runtime read: the scaffold refuses a bad name
    // before touching the library, and the validator fails closed on
    // an ungranted root or a missing library copy. Neither writes to
    // a project, and neither can approve.
    let read = |p: RuntimeReadParams| m.runtime_read(Parameters(p));
    let scaffold = |name: Option<&str>| RuntimeReadParams {
        action: RuntimeReadAction::Scaffold,
        name: name.map(Into::into),
        extends: None,
        reference: None,
        root_id: None,
        kit: None,
        options: None,
        size: None,
        dark: None,
    };
    assert!(read(scaffold(Some("Model"))).is_err());
    assert!(
        read(RuntimeReadParams {
            action: RuntimeReadAction::Validate,
            name: None,
            extends: None,
            reference: Some("orbit-view@1".into()),
            root_id: Some("nope".into()),
            kit: None,
            options: None,
            size: None,
            dark: None,
        })
        .is_err()
    );
    assert!(
        read(RuntimeReadParams {
            action: RuntimeReadAction::Validate,
            name: None,
            extends: None,
            reference: Some("nope@1".into()),
            root_id: None,
            kit: None,
            options: None,
            size: None,
            dark: None,
        })
        .is_err()
    );

    let covered = [
        "session",
        "file",
        "file_mutate",
        "paper",
        "export_read",
        "export_write",
        "scaffold",
        "sync_view",
        "sync_render",
        "structure",
        "search",
        "replace",
        "widget",
        "runtime_read",
        "runtime_install",
        "presence",
        "describe",
    ];
    for t in Maleficium::tool_router().list_all() {
        assert!(
            covered.contains(&t.name.as_ref()),
            "tool `{}` has no coverage case",
            t.name
        );
    }
}

fn search_params(action: SearchAction) -> SearchParams {
    SearchParams {
        root_id: "t".into(),
        action,
        pattern: None,
        query: None,
        regex: None,
        case_sensitive: None,
        whole_word: None,
        main_rel: None,
        max: None,
    }
}

fn replace_params(action: ReplaceAction) -> ReplaceParams {
    ReplaceParams {
        root_id: "t".into(),
        action,
        pattern: None,
        replacement: None,
        regex: None,
        case_sensitive: None,
        whole_word: None,
        main_rel: None,
        token: None,
        batch: None,
    }
}

/// Grouped `session` validates per action: `grant` needs `root`,
/// `info` takes nothing else, and an unknown action names the valid
/// list with a did-you-mean hint. The tool registers roots but writes
/// no project file, so it is honestly non-destructive.
#[test]
fn session_validates_per_action() {
    let tools = Maleficium::tool_router().list_all();
    let t = tools.iter().find(|t| t.name == "session").expect("session");
    let a = t.annotations.as_ref().expect("annotations");
    assert_eq!(a.read_only_hint, Some(false));
    assert_eq!(a.destructive_hint, Some(false));
    assert_eq!(a.idempotent_hint, Some(true));
    assert_eq!(a.open_world_hint, Some(false));
    let schema = serde_json::to_value(&*t.input_schema).unwrap();
    let mut props: Vec<&str> = schema["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    props.sort();
    assert_eq!(props, ["action", "root", "root_id"]);
    assert_eq!(schema["additionalProperties"], false);

    let m = Maleficium::default();
    let dir = core::test_scratch::dir("mcp-session");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let root = dunce::canonicalize(&dir).unwrap();
    let root = root.to_string_lossy().to_string();

    let err = m
        .session(Parameters(SessionParams {
            root_id: "sess".into(),
            action: SessionAction::Grant,
            root: None,
        }))
        .err()
        .expect("grant without a root fails");
    assert!(err.contains("root"), "{err}");
    let grant = m
        .session(Parameters(SessionParams {
            root_id: "sess".into(),
            action: SessionAction::Grant,
            root: Some(root.clone()),
        }))
        .expect("a grant registers")
        .0;
    assert_eq!(grant.path, root);
    let info = m
        .session(Parameters(SessionParams {
            root_id: "sess".into(),
            action: SessionAction::Info,
            root: None,
        }))
        .expect("an info reads back")
        .0;
    assert_eq!(info.path, root);
    let err = m
        .session(Parameters(SessionParams {
            root_id: "sess".into(),
            action: SessionAction::Info,
            root: Some(root),
        }))
        .err()
        .expect("info rejects a root");
    assert!(err.contains("takes no `root`"), "{err}");

    let err = serde_json::from_value::<SessionParams>(serde_json::json!({
        "root_id": "r", "action": "gran",
    }))
    .expect_err("a near-miss action fails");
    assert!(err.to_string().contains("did you mean `grant`?"), "{err}");
    assert!(
        serde_json::from_value::<SessionParams>(serde_json::json!({
            "root_id": "r", "action": "info", "root_id2": "x",
        }))
        .is_err()
    );
}

/// Grouped `file` validates per action: `read` needs `rel`, `list`
/// defaults it to the root, and an unknown action names the valid list
/// with a did-you-mean hint. Both actions only read, so the tool stays
/// honestly read-only.
#[test]
fn file_validates_per_action() {
    let tools = Maleficium::tool_router().list_all();
    let t = tools.iter().find(|t| t.name == "file").expect("file");
    let a = t.annotations.as_ref().expect("annotations");
    assert_eq!(a.read_only_hint, Some(true));
    assert_eq!(a.destructive_hint, Some(false));
    assert_eq!(a.idempotent_hint, Some(true));
    assert_eq!(a.open_world_hint, Some(false));
    let schema = serde_json::to_value(&*t.input_schema).unwrap();
    let mut props: Vec<&str> = schema["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    props.sort();
    assert_eq!(props, ["action", "rel", "root_id"]);
    assert_eq!(schema["additionalProperties"], false);

    let m = Maleficium::default();
    let dir = core::test_scratch::dir("mcp-file");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.tex"), "\\section{Hi}\n").unwrap();
    let root = dunce::canonicalize(&dir).unwrap();
    core::grant_root(&m.cx, "file", &root.to_string_lossy()).unwrap();

    let err = m
        .file(Parameters(FileParams {
            root_id: "file".into(),
            action: FileAction::Read,
            rel: None,
        }))
        .err()
        .expect("read without a rel fails");
    assert!(err.contains("rel"), "{err}");
    let read = m
        .file(Parameters(FileParams {
            root_id: "file".into(),
            action: FileAction::Read,
            rel: Some("main.tex".into()),
        }))
        .expect("a read reads")
        .0;
    let FileOut::Text(read) = read else {
        panic!("read returns its text");
    };
    assert!(read.text.contains("\\section{Hi}"));
    let list = m
        .file(Parameters(FileParams {
            root_id: "file".into(),
            action: FileAction::List,
            rel: None,
        }))
        .expect("a list lists")
        .0;
    let FileOut::Listing(list) = list else {
        panic!("list returns its entries");
    };
    assert!(list.entries.iter().any(|e| e.name == "main.tex"));

    let err = serde_json::from_value::<FileParams>(serde_json::json!({
        "root_id": "r", "action": "lis",
    }))
    .expect_err("a near-miss action fails");
    assert!(err.to_string().contains("did you mean `list`?"), "{err}");
    assert!(
        serde_json::from_value::<FileParams>(serde_json::json!({
            "root_id": "r", "action": "read", "rel": "m.tex", "dest": "/tmp/x",
        }))
        .is_err()
    );
}

/// Grouped `file_mutate` keeps the two-call delete confirm gate across
/// the split: `delete` without confirm is refused with the file's
/// absolute path, `undo` needs the trash path, each rejects the other's
/// fields, and an unknown action names the valid list with a
/// did-you-mean hint. The worst action deletes, so the tool is honestly
/// destructive.
#[test]
fn file_mutate_keeps_the_two_call_confirm_gate() {
    let tools = Maleficium::tool_router().list_all();
    let t = tools
        .iter()
        .find(|t| t.name == "file_mutate")
        .expect("file_mutate");
    let a = t.annotations.as_ref().expect("annotations");
    assert_eq!(a.read_only_hint, Some(false));
    assert_eq!(a.destructive_hint, Some(true));
    assert_eq!(a.idempotent_hint, Some(false));
    assert_eq!(a.open_world_hint, Some(false));
    let schema = serde_json::to_value(&*t.input_schema).unwrap();
    let mut props: Vec<&str> = schema["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    props.sort();
    assert_eq!(props, ["action", "confirm", "rel", "root_id", "trash_path"]);
    assert_eq!(schema["additionalProperties"], false);

    let m = Maleficium::default();
    let dir = core::test_scratch::dir("mcp-file-mutate");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("victim.txt"), "bye").unwrap();
    let root = dunce::canonicalize(&dir).unwrap();
    core::grant_root(&m.cx, "mut", &root.to_string_lossy()).unwrap();
    let abs = root.join("victim.txt").to_string_lossy().to_string();

    let delete = |rel: Option<&str>, confirm: Option<&str>, trash: Option<&str>| {
        m.file_mutate(Parameters(FileMutateParams {
            root_id: "mut".into(),
            action: FileMutateAction::Delete,
            rel: rel.map(Into::into),
            confirm: confirm.map(Into::into),
            trash_path: trash.map(Into::into),
        }))
    };
    let err = delete(None, None, None)
        .err()
        .expect("delete without a rel fails");
    assert!(err.contains("rel"), "{err}");
    let err = delete(Some("victim.txt"), None, None)
        .err()
        .expect("delete without confirm is refused");
    assert!(err.contains(&abs), "{err}");
    assert!(root.join("victim.txt").exists());
    let err = delete(Some("victim.txt"), None, Some("/tmp/t"))
        .err()
        .expect("delete rejects a trash path");
    assert!(err.contains("takes no `trash_path`"), "{err}");
    let trashed = delete(Some("victim.txt"), Some(&abs), None)
        .expect("the confirmed call deletes")
        .0;
    let FileMutateOut::Deleted(trashed) = trashed else {
        panic!("delete returns its trash path");
    };
    assert!(!root.join("victim.txt").exists());

    let undo = |rel: Option<&str>, confirm: Option<&str>, trash: Option<&str>| {
        m.file_mutate(Parameters(FileMutateParams {
            root_id: "mut".into(),
            action: FileMutateAction::Undo,
            rel: rel.map(Into::into),
            confirm: confirm.map(Into::into),
            trash_path: trash.map(Into::into),
        }))
    };
    let err = undo(None, None, None)
        .err()
        .expect("undo without a trash path fails");
    assert!(err.contains("trash_path"), "{err}");
    let err = undo(Some("victim.txt"), None, Some(&trashed.trash_path))
        .err()
        .expect("undo rejects a rel");
    assert!(err.contains("takes only `trash_path`"), "{err}");
    let restored = undo(None, None, Some(&trashed.trash_path))
        .expect("an undo restores")
        .0;
    let FileMutateOut::Restored(restored) = restored else {
        panic!("undo returns its restored path");
    };
    assert!(restored.path.ends_with("victim.txt"));
    assert_eq!(
        std::fs::read_to_string(root.join("victim.txt")).unwrap(),
        "bye"
    );

    let err = serde_json::from_value::<FileMutateParams>(serde_json::json!({
        "root_id": "r", "action": "delet", "rel": "v.txt",
    }))
    .expect_err("a near-miss action fails");
    assert!(err.to_string().contains("did you mean `delete`?"), "{err}");
    assert!(
        serde_json::from_value::<FileMutateParams>(serde_json::json!({
            "root_id": "r", "action": "delete", "rel": "v.txt", "approve": true,
        }))
        .is_err()
    );
}

/// Grouped `structure` validates per action: each reading action names
/// the file it needs and rejects the rest, `definition` takes kind and
/// key or rel, line and col (never both), and an unknown action names
/// the valid list with a did-you-mean hint. Six readings, no writes, so
/// the tool stays honestly read-only.
#[test]
fn structure_validates_per_action() {
    let m = Maleficium::default();
    let dir = core::test_scratch::dir("mcp-structure");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("main.tex"),
        "\\section{Hi}\\label{sec:hi}\nSee~\\ref{sec:hi}.\n",
    )
    .unwrap();
    let root = dunce::canonicalize(&dir).unwrap();
    core::grant_root(&m.cx, "st", &root.to_string_lossy()).unwrap();

    let base = |action: StructureAction| StructureParams {
        root_id: "st".into(),
        action,
        rel: None,
        main_rel: None,
        kind: None,
        key: None,
        line: None,
        col: None,
    };
    let call = |p: StructureParams| m.structure(Parameters(p));

    let mut p = base(StructureAction::Outline);
    let err = call(p.clone()).err().expect("outline without a rel fails");
    assert!(err.contains("rel"), "{err}");
    p.rel = Some("main.tex".into());
    p.main_rel = Some("main.tex".into());
    let err = call(p).err().expect("outline rejects a main file");
    assert!(err.contains("takes only `rel`"), "{err}");

    for action in [
        StructureAction::FileGraph,
        StructureAction::LabelsRefs,
        StructureAction::Citations,
        StructureAction::DocumentStructure,
    ] {
        let mut p = base(action);
        let err = call(p.clone())
            .err()
            .expect("a main-file reading without one fails");
        assert!(err.contains("main_rel"), "{err}");
        p.main_rel = Some("main.tex".into());
        p.key = Some("sec:hi".into());
        let err = call(p).err().expect("a main-file reading rejects a key");
        assert!(err.contains("takes only `main_rel`"), "{err}");
    }
    let mut p = base(StructureAction::FileGraph);
    p.main_rel = Some("main.tex".into());
    assert!(call(p).is_ok());

    let mut p = base(StructureAction::Definition);
    let err = call(p.clone())
        .err()
        .expect("definition without either spelling fails");
    assert!(err.contains("kind and key"), "{err}");
    p.kind = Some(maleficium_index::definition::RefKind::Label);
    let err = call(p.clone())
        .err()
        .expect("definition with kind but no key fails");
    assert!(err.contains("kind and key"), "{err}");
    p.key = Some("sec:hi".into());
    p.rel = Some("main.tex".into());
    let err = call(p.clone())
        .err()
        .expect("definition with both spellings fails");
    assert!(err.contains("not both"), "{err}");
    p.rel = None;
    let defined = call(p).expect("a kind-and-key lookup runs").0;
    assert!(matches!(defined, StructureOut::Definition(ref d) if d.lookup.is_some()));

    let err = serde_json::from_value::<StructureParams>(serde_json::json!({
        "root_id": "r", "action": "outlin", "rel": "m.tex",
    }))
    .expect_err("a near-miss action fails");
    assert!(err.to_string().contains("did you mean `outline`?"), "{err}");
    let err = serde_json::from_value::<StructureParams>(serde_json::json!({
        "root_id": "r", "action": "graph", "main_rel": "m.tex",
    }))
    .expect_err("an unknown action fails");
    assert!(
        err.to_string().contains(
            "[outline, file_graph, labels_refs, citations, document_structure, definition]"
        ),
        "{err}"
    );
    assert!(
        serde_json::from_value::<StructureParams>(serde_json::json!({
            "root_id": "r", "action": "outline", "rel": "m.tex", "fetch": true,
        }))
        .is_err()
    );
}

/// Grouped `sync_view` validates per action: each view action names
/// the target it needs and rejects the rest, before touching the
/// project. An unknown action names the valid list with a did-you-mean
/// hint. Every action only reads, so the tool stays honestly read-only
/// and keeps the snippet View for the model.
#[test]
fn sync_view_validates_per_action() {
    let tools = Maleficium::tool_router().list_all();
    let t = tools
        .iter()
        .find(|t| t.name == "sync_view")
        .expect("sync_view");
    let a = t.annotations.as_ref().expect("annotations");
    assert_eq!(a.read_only_hint, Some(true));
    assert_eq!(a.destructive_hint, Some(false));
    assert_eq!(a.idempotent_hint, Some(true));
    assert_eq!(a.open_world_hint, Some(false));
    assert!(t.output_schema.is_some());
    let schema = serde_json::to_value(&*t.input_schema).unwrap();
    let mut props: Vec<&str> = schema["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    props.sort();
    assert_eq!(
        props,
        [
            "action",
            "label",
            "line",
            "main_rel",
            "page",
            "root_id",
            "tex_rel",
            "with_image",
            "x",
            "y"
        ]
    );
    assert_eq!(schema["additionalProperties"], false);

    let m = Maleficium::default();
    let base = |action: SyncViewAction| SyncViewParams {
        root_id: "nope".into(),
        action,
        main_rel: "main.tex".into(),
        tex_rel: None,
        line: None,
        label: None,
        page: None,
        x: None,
        y: None,
        with_image: None,
    };
    let call = |p: SyncViewParams| m.sync_view(Parameters(p));

    let mut p = base(SyncViewAction::Forward);
    let Err(err) = call(p.clone()) else {
        panic!("forward without a target fails");
    };
    assert!(err.contains("tex_rel"), "{err}");
    p.tex_rel = Some("main.tex".into());
    let Err(err) = call(p.clone()) else {
        panic!("forward without a line fails");
    };
    assert!(err.contains("line"), "{err}");
    p.line = Some(10);
    p.label = Some("fig:x".into());
    let Err(err) = call(p) else {
        panic!("forward rejects a label");
    };
    assert!(err.contains("forward takes no `label`"), "{err}");

    let mut p = base(SyncViewAction::Inverse);
    let Err(err) = call(p.clone()) else {
        panic!("inverse without a page fails");
    };
    assert!(err.contains("page"), "{err}");
    p.page = Some(1);
    p.tex_rel = Some("main.tex".into());
    let Err(err) = call(p) else {
        panic!("inverse rejects a source file");
    };
    assert!(err.contains("inverse takes no `tex_rel`"), "{err}");

    let mut p = base(SyncViewAction::Snippet);
    p.page = Some(1);
    p.x = Some(3.0);
    let Err(err) = call(p) else {
        panic!("snippet rejects a position");
    };
    assert!(err.contains("snippet takes no `x`"), "{err}");

    let err = serde_json::from_value::<SyncViewParams>(serde_json::json!({
        "root_id": "r", "action": "foward", "main_rel": "m.tex", "tex_rel": "a.tex", "line": 1,
    }))
    .expect_err("a near-miss action fails");
    assert!(err.to_string().contains("did you mean `forward`?"), "{err}");
    assert!(
        serde_json::from_value::<SyncViewParams>(serde_json::json!({
            "root_id": "r", "action": "snippet", "main_rel": "m.tex", "page": 1, "approve": true,
        }))
        .is_err()
    );
}

/// `sync_render` keeps the re-render's contract across the split: it
/// names the snippet View, stays hidden from the model, and renders the
/// named page (or its region band) at the named scale. Per-action there
/// is only `render`; anything else names it with a did-you-mean hint.
#[test]
fn sync_render_keeps_the_app_only_rerender() {
    let tools = Maleficium::tool_router().list_all();
    let t = tools
        .iter()
        .find(|t| t.name == "sync_render")
        .expect("sync_render");
    let a = t.annotations.as_ref().expect("annotations");
    assert_eq!(a.read_only_hint, Some(true));
    assert_eq!(a.destructive_hint, Some(false));
    assert_eq!(a.idempotent_hint, Some(true));
    assert_eq!(a.open_world_hint, Some(false));
    assert!(t.output_schema.is_some());
    let schema = serde_json::to_value(&*t.input_schema).unwrap();
    let mut props: Vec<&str> = schema["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    props.sort();
    assert_eq!(
        props,
        ["action", "main_rel", "page", "region", "root_id", "scale"]
    );
    assert_eq!(schema["additionalProperties"], false);

    let err = serde_json::from_value::<SyncRenderParams>(serde_json::json!({
        "root_id": "r", "action": "rendr", "main_rel": "m.tex", "page": 1,
    }))
    .expect_err("a near-miss action fails");
    assert!(err.to_string().contains("did you mean `render`?"), "{err}");
    assert!(
        serde_json::from_value::<SyncRenderParams>(serde_json::json!({
            "root_id": "r", "action": "render", "main_rel": "m.tex", "page": 1, "wait_ms": 3,
        }))
        .is_err()
    );
}

/// Grouped `scaffold` validates per action: `list` takes nothing,
/// `create` needs the template, the parent folder and the name, and an
/// unknown action names the valid list with a did-you-mean hint. Only
/// `create` writes (outside any project), so the tool is honestly
/// non-idempotent.
#[test]
fn scaffold_validates_per_action() {
    let tools = Maleficium::tool_router().list_all();
    let t = tools
        .iter()
        .find(|t| t.name == "scaffold")
        .expect("scaffold");
    let a = t.annotations.as_ref().expect("annotations");
    assert_eq!(a.read_only_hint, Some(false));
    assert_eq!(a.destructive_hint, Some(false));
    assert_eq!(a.idempotent_hint, Some(false));
    assert_eq!(a.open_world_hint, Some(false));
    assert!(t.output_schema.is_some());
    let schema = serde_json::to_value(&*t.input_schema).unwrap();
    let mut props: Vec<&str> = schema["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    props.sort();
    assert_eq!(
        props,
        [
            "action",
            "main_rel",
            "name",
            "parent_dir",
            "root_id",
            "template"
        ]
    );
    assert_eq!(schema["additionalProperties"], false);

    let m = Maleficium::default();
    let list = m
        .scaffold(Parameters(ScaffoldParams {
            action: ScaffoldAction::List,
            template: None,
            parent_dir: None,
            name: None,
            root_id: None,
            main_rel: None,
        }))
        .expect("a list lists")
        .0;
    let ScaffoldOut::List(list) = list else {
        panic!("list returns its templates");
    };
    assert!(!list.templates.is_empty());
    let err = m
        .scaffold(Parameters(ScaffoldParams {
            action: ScaffoldAction::List,
            template: Some("article".into()),
            parent_dir: None,
            name: None,
            root_id: None,
            main_rel: None,
        }))
        .err()
        .expect("list rejects a template");
    assert!(err.contains("takes no `template`"), "{err}");

    let create = |template: Option<&str>, parent: Option<&str>, name: Option<&str>| {
        m.scaffold(Parameters(ScaffoldParams {
            action: ScaffoldAction::Create,
            template: template.map(Into::into),
            parent_dir: parent.map(Into::into),
            name: name.map(Into::into),
            root_id: None,
            main_rel: None,
        }))
    };
    let dir = core::test_scratch::dir("mcp-scaffold");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let parent = dir.to_string_lossy().to_string();
    let err = create(None, Some(&parent), Some("p1"))
        .err()
        .expect("create without a template fails");
    assert!(err.contains("template"), "{err}");
    let err = create(Some("welcome"), None, Some("p1"))
        .err()
        .expect("create without a parent fails");
    assert!(err.contains("parent_dir"), "{err}");
    let created = create(Some("welcome"), Some(&parent), Some("p1"))
        .expect("a create creates")
        .0;
    let ScaffoldOut::Created(created) = created else {
        panic!("create returns its project");
    };
    assert!(
        std::path::Path::new(&created.root)
            .join(created.main.as_str())
            .is_file()
    );
    let err = create(Some("welcome"), Some(&parent), Some("p1"))
        .err()
        .expect("create refuses a folder in use");
    assert!(err.contains("not empty"), "{err}");

    // The interactive package goes beside a granted project's main file,
    // never over the project's own copy.
    let add = |root_id: Option<&str>, main_rel: Option<&str>| {
        m.scaffold(Parameters(ScaffoldParams {
            action: ScaffoldAction::AddInteractivePackage,
            template: None,
            parent_dir: None,
            name: None,
            root_id: root_id.map(Into::into),
            main_rel: main_rel.map(Into::into),
        }))
    };
    let (canon, root_id) = core::grant_project(&m.cx, &created.root).unwrap();
    let err = add(Some(&root_id), Some(created.main.as_str()))
        .err()
        .expect("the welcome project already has the package");
    assert!(err.contains("already exists"), "{err}");
    std::fs::remove_file(canon.join("maleficium-interactive.sty")).unwrap();
    let err = add(Some(&root_id), None)
        .err()
        .expect("add without a main file fails");
    assert!(err.contains("main_rel"), "{err}");
    let added = add(Some(&root_id), Some(created.main.as_str()))
        .expect("an add adds")
        .0;
    let ScaffoldOut::Added(added) = added else {
        panic!("add returns the path it wrote");
    };
    assert_eq!(added.path, "maleficium-interactive.sty");
    assert!(canon.join("maleficium-interactive.sty").is_file());

    let err = serde_json::from_value::<ScaffoldParams>(serde_json::json!({
        "action": "creat", "template": "article", "parent_dir": "/tmp/x", "name": "p",
    }))
    .expect_err("a near-miss action fails");
    assert!(err.to_string().contains("did you mean `create`?"), "{err}");
    assert!(
        serde_json::from_value::<ScaffoldParams>(serde_json::json!({
            "action": "list", "root": "r",
        }))
        .is_err()
    );
    let err = m
        .scaffold(Parameters(ScaffoldParams {
            action: ScaffoldAction::List,
            template: None,
            parent_dir: None,
            name: None,
            root_id: Some("r".into()),
            main_rel: None,
        }))
        .err()
        .expect("list rejects a root");
    assert!(err.contains("takes no `root_id`"), "{err}");
}

/// `describe` is the read-only reference behind the short upfront
/// descriptions: one cluster's schema, hints, examples and token-flow,
/// narrowed to one action when asked. Unknown clusters and actions name
/// the valid list with a did-you-mean hint; single-purpose tools take
/// no action. Every registered tool resolves, every grouped action has a
/// calling-rules note, and widget authoring's reference documents ride
/// on runtime_read and widget.
#[test]
fn describe_reports_every_cluster_and_action() {
    let tools = Maleficium::tool_router().list_all();
    let t = tools
        .iter()
        .find(|t| t.name == "describe")
        .expect("describe");
    let a = t.annotations.as_ref().expect("annotations");
    assert_eq!(a.read_only_hint, Some(true));
    assert_eq!(a.destructive_hint, Some(false));
    assert_eq!(a.idempotent_hint, Some(true));
    assert_eq!(a.open_world_hint, Some(false));
    assert!(t.output_schema.is_some());
    let schema = serde_json::to_value(&*t.input_schema).unwrap();
    let mut props: Vec<&str> = schema["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    props.sort();
    assert_eq!(props, ["action", "cluster"]);
    assert_eq!(schema["additionalProperties"], false);

    let m = Maleficium::default();
    let describe = |cluster: &str, action: Option<&str>| {
        m.describe(Parameters(DescribeParams {
            cluster: cluster.into(),
            action: action.map(Into::into),
        }))
    };
    // Every registered tool resolves to its own description and schema.
    for tool in &tools {
        let out = describe(&tool.name, None)
            .unwrap_or_else(|e| panic!("describe resolves `{}`: {e}", tool.name))
            .0;
        assert_eq!(out.cluster, tool.name);
        assert!(out.action.is_none());
        assert_eq!(
            out.description,
            tool.description.as_deref().unwrap_or(""),
            "{}",
            tool.name
        );
        assert!(out.input_schema.is_object(), "{}", tool.name);
        assert!(!out.token_flow.is_empty(), "{}", tool.name);
    }
    // Widget authoring reads its whole reference over MCP: runtime_read
    // carries the runtime contract and the kit, widget the paper side,
    // each pointing at the other; other clusters carry none.
    let rt = describe("runtime_read", None).unwrap().0;
    let docs = rt.docs.expect("runtime_read docs");
    assert!(docs.starts_with("# Custom widget runtimes"));
    for part in [
        "### Document params (protocol 2)",
        "## Extending a built-in",
        "# m-kit modules",
        "# Worked examples",
        "## series@1/index.html",
        "## chart-tip@1/tooltip.js",
    ] {
        assert!(docs.contains(part), "runtime_read docs lack {part}");
    }
    assert!(rt.hints.iter().any(|h| h.contains("describe widget")));
    let w = describe("widget", None).unwrap().0;
    let docs = w.docs.expect("widget docs");
    assert!(docs.starts_with("# Interactive papers"));
    assert!(docs.contains("## Document params"));
    assert!(w.hints.iter().any(|h| h.contains("describe runtime_read")));
    assert!(describe("paper", None).unwrap().0.docs.is_none());
    // Every grouped action validates and carries its calling rules.
    let mut noted = 0;
    for tool in &tools {
        if let Some(actions) = cluster_actions(&tool.name) {
            assert!(!actions.is_empty(), "{}", tool.name);
            for action in actions {
                let out = describe(&tool.name, Some(action))
                    .unwrap_or_else(|e| panic!("describe resolves `{}` `{action}`: {e}", tool.name))
                    .0;
                assert_eq!(out.action.as_deref(), Some(*action));
                assert!(!out.hints.is_empty(), "{} {action}", tool.name);
                assert!(!out.examples.is_empty(), "{} {action}", tool.name);
                {
                    let mut seen = std::collections::HashSet::new();
                    for e in &out.examples {
                        assert!(
                            seen.insert(e.to_string()),
                            "duplicate example in {} {action}",
                            tool.name
                        );
                    }
                }
                assert!(action_notes(&tool.name, action).is_some());
                noted += 1;
            }
        } else {
            let Err(err) = describe(&tool.name, Some("nope")) else {
                panic!("`{}` takes no action", tool.name);
            };
            assert!(err.contains("takes no action"), "{err}");
        }
    }
    assert!(noted >= 30, "every grouped action has a note, got {noted}");

    let Err(err) = describe("structur", None) else {
        panic!("a near-miss cluster fails");
    };
    assert!(err.contains("did you mean `structure`?"), "{err}");
    let Err(err) = describe("structure", Some("outlin")) else {
        panic!("a near-miss action fails");
    };
    assert!(err.contains("did you mean `outline`?"), "{err}");
    let Err(err) = describe("runtime_install", Some("tail")) else {
        panic!("an action on a single-purpose tool fails");
    };
    assert!(err.contains("takes no action"), "{err}");
    assert!(
        serde_json::from_value::<DescribeParams>(serde_json::json!({
            "cluster": "structure", "action": "outline", "verbose": true,
        }))
        .is_err()
    );

    // The coverage case exercises describe beside the other tools.
    let out = describe("sync_view", Some("snippet")).unwrap().0;
    assert_eq!(out.cluster, "sync_view");
    assert!(out.hints.iter().any(|h| h.contains("with_image")));
}

/// Grouped `search` validates per action: `search` needs `pattern`,
/// `find_files` needs `query`, each rejects the other's fields, and an
/// unknown action names the valid list with a did-you-mean hint. The
/// tool stays read-only: only `replace` writes.
#[test]
fn search_validates_per_action() {
    let tools = Maleficium::tool_router().list_all();
    let t = tools.iter().find(|t| t.name == "search").expect("search");
    let a = t.annotations.as_ref().expect("annotations");
    assert_eq!(a.read_only_hint, Some(true));
    assert_eq!(a.destructive_hint, Some(false));
    assert_eq!(a.idempotent_hint, Some(true));
    assert_eq!(a.open_world_hint, Some(false));

    let m = Maleficium::default();
    let err = m
        .search(Parameters(search_params(SearchAction::Search)))
        .err()
        .expect("search without a pattern fails");
    assert!(err.contains("pattern"), "{err}");

    let err = m
        .search(Parameters(search_params(SearchAction::FindFiles)))
        .err()
        .expect("find_files without a query fails");
    assert!(err.contains("query"), "{err}");

    let mut query_on_search = search_params(SearchAction::Search);
    query_on_search.pattern = Some("x".into());
    query_on_search.query = Some("x".into());
    let err = m
        .search(Parameters(query_on_search))
        .err()
        .expect("search rejects `query`");
    assert!(err.contains("find_files"), "{err}");

    let mut pattern_on_files = search_params(SearchAction::FindFiles);
    pattern_on_files.query = Some("main".into());
    pattern_on_files.pattern = Some("main".into());
    let err = m
        .search(Parameters(pattern_on_files))
        .err()
        .expect("find_files rejects `pattern`");
    assert!(err.contains("find_files takes only query + max"), "{err}");

    let err = serde_json::from_value::<SearchParams>(serde_json::json!({
        "root_id": "r", "action": "find", "query": "x",
    }))
    .expect_err("an unknown action fails");
    assert!(err.to_string().contains("[search, find_files]"), "{err}");

    let err = serde_json::from_value::<SearchParams>(serde_json::json!({
        "root_id": "r", "action": "serach", "pattern": "x",
    }))
    .expect_err("a near-miss action fails");
    assert!(err.to_string().contains("did you mean `search`?"), "{err}");
}

/// Grouped `replace` keeps the token state machine across the split:
/// preview, apply and undo restore bytes, a token applies once, and a
/// plan over files changed since the preview is refused whole. Each
/// action names the field it needs. The worst action writes, so the
/// tool is honestly destructive.
#[test]
fn replace_token_flow() {
    let tools = Maleficium::tool_router().list_all();
    let t = tools.iter().find(|t| t.name == "replace").expect("replace");
    let a = t.annotations.as_ref().expect("annotations");
    assert_eq!(a.read_only_hint, Some(false));
    assert_eq!(a.destructive_hint, Some(true));
    assert_eq!(a.idempotent_hint, Some(false));
    assert_eq!(a.open_world_hint, Some(false));

    let m = Maleficium::default();
    let dir = core::test_scratch::dir("mcp-replace-flow");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.tex"), "\\section{Hi}\n").unwrap();
    let root = dunce::canonicalize(&dir).unwrap();
    core::grant_root(&m.cx, "flow", &root.to_string_lossy()).unwrap();
    let before = std::fs::read_to_string(root.join("main.tex")).unwrap();

    let mut preview = replace_params(ReplaceAction::Preview);
    preview.root_id = "flow".into();
    preview.pattern = Some("Hi".into());
    preview.replacement = Some("Hello".into());
    let ReplaceOut::Preview(plan) = m.replace(Parameters(preview)).unwrap().0 else {
        panic!("preview returns its plan");
    };
    assert!(!plan.token.is_empty());

    let mut apply = replace_params(ReplaceAction::Apply);
    apply.root_id = "flow".into();
    apply.token = Some(plan.token.clone());
    let ReplaceOut::Applied(done) = m.replace(Parameters(apply)).unwrap().0 else {
        panic!("apply returns what it wrote");
    };
    assert!(done.written.iter().any(|w| w.as_str() == "main.tex"));
    assert!(
        std::fs::read_to_string(root.join("main.tex"))
            .unwrap()
            .contains("Hello")
    );

    let mut again = replace_params(ReplaceAction::Apply);
    again.root_id = "flow".into();
    again.token = Some(plan.token.clone());
    let err = m
        .replace(Parameters(again))
        .err()
        .expect("a spent token fails");
    assert!(err.contains("unknown or expired"), "{err}");

    let mut undo = replace_params(ReplaceAction::Undo);
    undo.root_id = "flow".into();
    undo.batch = Some(done.batch);
    let ReplaceOut::Undone(restored) = m.replace(Parameters(undo)).unwrap().0 else {
        panic!("undo returns what it restored");
    };
    assert!(restored.restored.iter().any(|f| f.rel == "main.tex"));
    assert_eq!(
        std::fs::read_to_string(root.join("main.tex")).unwrap(),
        before
    );

    // A file changed after the preview refuses the whole plan.
    let mut preview = replace_params(ReplaceAction::Preview);
    preview.root_id = "flow".into();
    preview.pattern = Some("Hi".into());
    preview.replacement = Some("Hello".into());
    let ReplaceOut::Preview(stale) = m.replace(Parameters(preview)).unwrap().0 else {
        panic!("preview returns its plan");
    };
    std::fs::write(root.join("main.tex"), "edited elsewhere\n").unwrap();
    let mut apply = replace_params(ReplaceAction::Apply);
    apply.root_id = "flow".into();
    apply.token = Some(stale.token);
    let err = m
        .replace(Parameters(apply))
        .err()
        .expect("a stale plan is refused");
    assert!(err.contains("nothing replaced"), "{err}");
    assert_eq!(
        std::fs::read_to_string(root.join("main.tex")).unwrap(),
        "edited elsewhere\n",
        "a refused plan writes nothing"
    );

    let mut no_replacement = replace_params(ReplaceAction::Preview);
    no_replacement.pattern = Some("x".into());
    let err = m
        .replace(Parameters(no_replacement))
        .err()
        .expect("preview without a replacement fails");
    assert!(err.contains("replacement"), "{err}");

    let err = m
        .replace(Parameters(replace_params(ReplaceAction::Apply)))
        .err()
        .expect("apply without a token fails");
    assert!(err.contains("token"), "{err}");

    let err = m
        .replace(Parameters(replace_params(ReplaceAction::Undo)))
        .err()
        .expect("undo without a batch fails");
    assert!(err.contains("batch"), "{err}");

    let err = serde_json::from_value::<ReplaceParams>(serde_json::json!({
        "root_id": "r", "action": "aply", "token": "t",
    }))
    .expect_err("a near-miss action fails");
    assert!(err.to_string().contains("did you mean `apply`?"), "{err}");
}

/// The grouped tools refuse unknown fields at the schema and at the
/// action: serde rejects extras (mirroring `app_request_open`), the
/// schemas carry `additionalProperties: false`, and the property lists
/// stay flat objects. Handler checks catch per-action extras the
/// schema cannot see, before touching the project.
#[test]
fn search_and_replace_reject_unknown_fields() {
    let tools = Maleficium::tool_router().list_all();
    let schema_of = |name: &str| {
        let t = tools.iter().find(|t| t.name == name).expect(name);
        serde_json::to_value(&*t.input_schema).unwrap()
    };
    let search_schema = schema_of("search");
    let mut search_props: Vec<&str> = search_schema["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    search_props.sort();
    assert_eq!(
        search_props,
        [
            "action",
            "case_sensitive",
            "main_rel",
            "max",
            "pattern",
            "query",
            "regex",
            "root_id",
            "whole_word"
        ]
    );
    let replace_schema = schema_of("replace");
    let mut replace_props: Vec<&str> = replace_schema["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    replace_props.sort();
    assert_eq!(
        replace_props,
        [
            "action",
            "batch",
            "case_sensitive",
            "main_rel",
            "pattern",
            "regex",
            "replacement",
            "root_id",
            "token",
            "whole_word"
        ]
    );
    for name in ["search", "replace"] {
        assert_eq!(schema_of(name)["additionalProperties"], false, "{name}");
    }
    assert!(
        serde_json::from_value::<SearchParams>(serde_json::json!({
            "root_id": "r", "action": "search", "pattern": "x", "token": "t",
        }))
        .is_err()
    );
    assert!(
        serde_json::from_value::<ReplaceParams>(serde_json::json!({
            "root_id": "r", "action": "apply", "token": "t", "approve": true,
        }))
        .is_err()
    );

    // Per-action extras die in the handler, on an ungranted root: no
    // project is touched to learn the fields do not belong.
    let m = Maleficium::default();
    let mut apply = replace_params(ReplaceAction::Apply);
    apply.token = Some("t".into());
    apply.batch = Some("b".into());
    let err = m
        .replace(Parameters(apply))
        .err()
        .expect("apply rejects `batch`");
    assert!(err.contains("apply takes only `token`"), "{err}");
}

/// Grouped `paper` validates per action: `start` compiles a project
/// and returns a job id, `poll` and `cancel` name that job, and the
/// readings name the project they read. Each action rejects the rest
/// before touching the project, and an unknown action names the valid
/// list with a did-you-mean hint. `start` can fetch, so the tool is
/// honestly open-world; nothing it does is destructive.
#[test]
fn paper_validates_per_action() {
    let tools = Maleficium::tool_router().list_all();
    let t = tools.iter().find(|t| t.name == "paper").expect("paper");
    let a = t.annotations.as_ref().expect("annotations");
    assert_eq!(a.read_only_hint, Some(false));
    assert_eq!(a.destructive_hint, Some(false));
    assert_eq!(a.idempotent_hint, Some(false));
    assert_eq!(a.open_world_hint, Some(true));
    assert!(t.output_schema.is_some());
    let schema = serde_json::to_value(&*t.input_schema).unwrap();
    let mut props: Vec<&str> = schema["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    props.sort();
    assert_eq!(
        props,
        [
            "action",
            "job_id",
            "main_rel",
            "max",
            "networked",
            "root_id",
            "tail_lines",
            "wait_ms"
        ]
    );
    assert_eq!(schema["additionalProperties"], false);
    assert!(
        serde_json::from_value::<PaperParams>(
            serde_json::json!({"action": "start", "root_id": "r", "main_rel": "m.tex"})
        )
        .is_ok()
    );
    assert!(
        serde_json::from_value::<PaperParams>(
            serde_json::json!({"action": "poll", "job_id": "job-1", "approve": true})
        )
        .is_err()
    );

    let m = Maleficium::default();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let paper = |p: PaperParams| rt.block_on(m.paper(Parameters(p)));
    let base = |action: PaperAction| PaperParams {
        action,
        root_id: None,
        job_id: None,
        main_rel: None,
        networked: None,
        tail_lines: None,
        wait_ms: None,
        max: None,
    };
    // Per-action extras die in the handler: no project is touched to
    // learn the fields do not belong.
    let mut start = base(PaperAction::Start);
    start.job_id = Some("job-1".into());
    let err = paper(start).err().expect("start rejects a job id");
    assert!(err.contains("takes no `job_id`"), "{err}");

    let mut start = base(PaperAction::Start);
    start.root_id = Some("nope".into());
    start.main_rel = Some("main.tex".into());
    start.max = Some(10);
    let err = paper(start).err().expect("start rejects a max");
    assert!(err.contains("takes no `max`"), "{err}");

    let err = paper(base(PaperAction::Poll))
        .err()
        .expect("poll without a job fails");
    assert!(err.contains("job_id"), "{err}");

    let mut poll = base(PaperAction::Poll);
    poll.job_id = Some("job-1".into());
    poll.root_id = Some("r".into());
    let err = paper(poll).err().expect("poll rejects a root");
    assert!(err.contains("poll takes only"), "{err}");

    let mut cancel = base(PaperAction::Cancel);
    cancel.root_id = Some("r".into());
    cancel.job_id = Some("job-1".into());
    let err = paper(cancel).err().expect("cancel rejects a root");
    assert!(err.contains("cancel takes only"), "{err}");

    let err = paper(base(PaperAction::Diagnostics))
        .err()
        .expect("diagnostics without a root fails");
    assert!(err.contains("root_id"), "{err}");

    let mut prechecks = base(PaperAction::Prechecks);
    prechecks.root_id = Some("r".into());
    prechecks.main_rel = Some("m.tex".into());
    prechecks.max = Some(10);
    let err = paper(prechecks).err().expect("prechecks rejects a max");
    assert!(err.contains("prechecks takes only"), "{err}");

    let mut readiness = base(PaperAction::Readiness);
    readiness.root_id = Some("r".into());
    readiness.main_rel = Some("m.tex".into());
    let err = paper(readiness)
        .err()
        .expect("readiness rejects a main file");
    assert!(err.contains("readiness takes only"), "{err}");

    let mut output = base(PaperAction::Output);
    output.main_rel = Some("m.tex".into());
    let err = paper(output).err().expect("output without a root fails");
    assert!(err.contains("root_id"), "{err}");

    let mut log = base(PaperAction::Log);
    log.main_rel = Some("m.tex".into());
    let err = paper(log).err().expect("log without a root fails");
    assert!(err.contains("root_id"), "{err}");

    let mut log = base(PaperAction::Log);
    log.root_id = Some("r".into());
    log.main_rel = Some("m.tex".into());
    log.job_id = Some("job-1".into());
    let err = paper(log).err().expect("log rejects a job");
    assert!(err.contains("log takes only"), "{err}");

    let err = serde_json::from_value::<PaperParams>(serde_json::json!({
        "action": "pol", "job_id": "job-1",
    }))
    .expect_err("a near-miss action fails");
    assert!(err.to_string().contains("did you mean `poll`?"), "{err}");
    let err = serde_json::from_value::<PaperParams>(serde_json::json!({
        "action": "cancelled", "job_id": "job-1",
    }))
    .expect_err("an unknown action fails");
    assert!(
        err.to_string()
            .contains("[start, poll, cancel, diagnostics, prechecks, readiness, output, log]"),
        "{err}"
    );
}

/// Grouped tools stay under the token budget: every registered tool
/// costs under 1000 tokens of input schema plus description (chars/4),
/// so a later noun tool that creeps over fails here instead of in a
/// rescan. The count lands the phase at 17 tools: 27 minus the 13
/// folded, plus the 3 grouped nouns.
#[test]
fn grouped_tools_stay_under_token_budget() {
    let tools = Maleficium::tool_router().list_all();
    assert_eq!(tools.len(), 17, "the phase lands at 17 tools");
    for t in &tools {
        let schema = serde_json::to_value(&*t.input_schema).unwrap().to_string();
        let desc = t.description.as_deref().unwrap_or("");
        let est = (schema.len() + desc.len()) / 4;
        assert!(
            est < 1000,
            "tool `{}` costs ~{est} tokens (input schema {} chars + description {} chars)",
            t.name,
            schema.len(),
            desc.len()
        );
    }
}
