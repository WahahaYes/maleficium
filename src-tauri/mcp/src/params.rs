//! Tool parameter and result types, their action enums, and the helpers that
//! parse actions.

use serde::{Deserialize, Serialize};
use typed_path::Utf8UnixPathBuf;

use maleficium_core as core;

#[derive(Debug, Clone, Copy, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SessionAction {
    Grant,
    Info,
}

impl<'de> Deserialize<'de> for SessionAction {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        match s.as_str() {
            "grant" => Ok(Self::Grant),
            "info" => Ok(Self::Info),
            other => Err(serde::de::Error::custom(unknown_action(
                other,
                &["grant", "info"],
            ))),
        }
    }
}

/// Unknown fields are refused: a session call names a root and an action,
/// nothing that could approve, fetch or write.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct SessionParams {
    pub(crate) root_id: String,
    pub(crate) action: SessionAction,
    /// Required iff action is grant: the absolute folder to grant.
    pub(crate) root: Option<String>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct PathOut {
    pub(crate) path: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FileAction {
    Read,
    List,
}

impl<'de> Deserialize<'de> for FileAction {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        match s.as_str() {
            "read" => Ok(Self::Read),
            "list" => Ok(Self::List),
            other => Err(serde::de::Error::custom(unknown_action(
                other,
                &["read", "list"],
            ))),
        }
    }
}

/// Unknown fields are refused: a file call names a project, an action and
/// a path, nothing that could approve, fetch or write.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct FileParams {
    pub(crate) root_id: String,
    pub(crate) action: FileAction,
    /// Required iff action is read; the level to list iff action is list
    /// (defaults to the root).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "core::fs::de::rel_opt"
    )]
    #[schemars(with = "Option<String>")]
    pub(crate) rel: Option<Utf8UnixPathBuf>,
}

/// The `file` result for one action, verbatim: `read` the file's text,
/// `list` the level's entries.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub(crate) enum FileOut {
    Text(TextOut),
    Listing(ListOut),
}

// An untagged union has no object schema of its own; name the object shape
// explicitly so `opencode mcp list` keeps accepting the server.
impl schemars::JsonSchema for FileOut {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "FileOut".into()
    }
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "object",
            "description": "Per-action result, verbatim: `read` returns the file's text, `list` returns the level's entries.",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FileMutateAction {
    Delete,
    Undo,
}

impl<'de> Deserialize<'de> for FileMutateAction {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        match s.as_str() {
            "delete" => Ok(Self::Delete),
            "undo" => Ok(Self::Undo),
            other => Err(serde::de::Error::custom(unknown_action(
                other,
                &["delete", "undo"],
            ))),
        }
    }
}

/// Unknown fields are refused: a mutation names a project, an action and
/// the path that action needs, nothing that could approve or fetch.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct FileMutateParams {
    pub(crate) root_id: String,
    pub(crate) action: FileMutateAction,
    /// Required iff action is delete.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "core::fs::de::rel_opt"
    )]
    #[schemars(with = "Option<String>")]
    pub(crate) rel: Option<Utf8UnixPathBuf>,
    /// Iff action is delete: the absolute path from the refused first call.
    pub(crate) confirm: Option<String>,
    /// Required iff action is undo: the trash path from a `delete`.
    pub(crate) trash_path: Option<String>,
}

/// The `file_mutate` result for one action, verbatim: `delete` the trash
/// path, `undo` the restored path.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub(crate) enum FileMutateOut {
    Deleted(DeleteOut),
    Restored(PathOut),
}

// Same object-shape naming as `FileOut`: the union serializes as the
// bare per-action record.
impl schemars::JsonSchema for FileMutateOut {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "FileMutateOut".into()
    }
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "object",
            "description": "Per-action result, verbatim: `delete` returns the trash path, `undo` returns the restored path.",
        })
    }
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct EntryOut {
    pub(crate) name: String,
    pub(crate) entry_type: String,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct ListOut {
    pub(crate) entries: Vec<EntryOut>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StructureAction {
    Outline,
    FileGraph,
    LabelsRefs,
    Citations,
    DocumentStructure,
    Definition,
}

impl<'de> Deserialize<'de> for StructureAction {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        match s.as_str() {
            "outline" => Ok(Self::Outline),
            "file_graph" => Ok(Self::FileGraph),
            "labels_refs" => Ok(Self::LabelsRefs),
            "citations" => Ok(Self::Citations),
            "document_structure" => Ok(Self::DocumentStructure),
            "definition" => Ok(Self::Definition),
            other => Err(serde::de::Error::custom(unknown_action(
                other,
                &[
                    "outline",
                    "file_graph",
                    "labels_refs",
                    "citations",
                    "document_structure",
                    "definition",
                ],
            ))),
        }
    }
}

/// Unknown fields are refused: a structure call names a project, an action
/// and the file or key that action needs, nothing that could approve,
/// fetch or write.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct StructureParams {
    pub(crate) root_id: String,
    pub(crate) action: StructureAction,
    /// Required iff action is outline, or for the at-position spelling of
    /// definition (with `line` and `col`).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "core::fs::de::rel_opt"
    )]
    #[schemars(with = "Option<String>")]
    pub(crate) rel: Option<Utf8UnixPathBuf>,
    /// Required iff action is file_graph, labels_refs, citations or
    /// document_structure; optional for definition (inputs resolve from its
    /// directory, else from the root).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "core::fs::de::rel_opt"
    )]
    #[schemars(with = "Option<String>")]
    pub(crate) main_rel: Option<Utf8UnixPathBuf>,
    /// Iff action is definition, with `key`: the reference kind (label,
    /// citation, macro or input).
    pub(crate) kind: Option<maleficium_index::definition::RefKind>,
    /// Iff action is definition, with `kind`.
    pub(crate) key: Option<String>,
    /// Iff action is definition, with `rel` and `col`: the 1-based line.
    pub(crate) line: Option<u64>,
    /// Iff action is definition, with `rel` and `line`: the UTF-16 column.
    pub(crate) col: Option<u64>,
}

/// The `structure` result for one action, verbatim: each action returns
/// what its old tool returned.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub(crate) enum StructureOut {
    Outline(core::structure::OutlineDoc),
    FileGraph(core::structure::FileGraph),
    LabelsRefs(core::structure::LabelsRefs),
    Citations(core::structure::Citations),
    Document(core::document::DocumentStructure),
    Definition(DefinitionOut),
}

// An untagged union has no object schema of its own; name the object shape
// explicitly so `opencode mcp list` keeps accepting the server.
impl schemars::JsonSchema for StructureOut {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "StructureOut".into()
    }
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "object",
            "description": "Per-action result, verbatim: `outline` the file's sections, `file_graph` its inputs, `labels_refs` its labels and uses, `citations` its cites, `document_structure` the conversion, `definition` the lookup.",
        })
    }
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct TextOut {
    pub(crate) text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PaperAction {
    Start,
    Poll,
    Cancel,
    Diagnostics,
    Prechecks,
    Readiness,
    Output,
    Log,
}

impl<'de> Deserialize<'de> for PaperAction {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        match s.as_str() {
            "start" => Ok(Self::Start),
            "poll" => Ok(Self::Poll),
            "cancel" => Ok(Self::Cancel),
            "diagnostics" => Ok(Self::Diagnostics),
            "prechecks" => Ok(Self::Prechecks),
            "readiness" => Ok(Self::Readiness),
            "output" => Ok(Self::Output),
            "log" => Ok(Self::Log),
            other => Err(serde::de::Error::custom(unknown_action(
                other,
                &[
                    "start",
                    "poll",
                    "cancel",
                    "diagnostics",
                    "prechecks",
                    "readiness",
                    "output",
                    "log",
                ],
            ))),
        }
    }
}

/// Unknown fields are refused: a paper call names an action and the fields
/// that action needs. `start` compiles (optionally fetching first), `poll`
/// and `cancel` name a job, the readings name a project and main file, and
/// `readiness` names only a project. `log` tails the engine log shard for
/// the main file's dir.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct PaperParams {
    pub(crate) action: PaperAction,
    /// Required iff action is start, diagnostics, prechecks, readiness or
    /// output.
    pub(crate) root_id: Option<String>,
    /// Required iff action is poll or cancel: the job id from `start`.
    pub(crate) job_id: Option<String>,
    /// Iff action is start: the main file; absent resolves the same main
    /// file the app would. Required iff action is diagnostics, prechecks,
    /// output or log.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "core::fs::de::rel_opt"
    )]
    #[schemars(with = "Option<String>")]
    pub(crate) main_rel: Option<Utf8UnixPathBuf>,
    /// Iff action is start: fetch everything online first, then prove it
    /// compiles from the cache alone (the app's Make Available Offline).
    pub(crate) networked: Option<bool>,
    /// Iff action is poll: how many lines back to report (default 50).
    pub(crate) tail_lines: Option<usize>,
    /// Iff action is poll: wait up to this long (ms, at most 60000) for a
    /// running job to finish before answering.
    pub(crate) wait_ms: Option<u64>,
    /// Iff action is diagnostics or log: cap rows (default 100 for
    /// diagnostics, 50 for log).
    pub(crate) max: Option<usize>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct CompileRunOut {
    pub(crate) job_id: String,
    /// The main file the job compiles (root-relative).
    #[schemars(with = "String")]
    pub(crate) main_rel: Utf8UnixPathBuf,
}

/// The longest a poll waits for a running job, and how often it looks.
pub(crate) const MAX_POLL_WAIT_MS: u64 = 60_000;
pub(crate) const POLL_STEP: std::time::Duration = std::time::Duration::from_millis(200);

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct CompilePollOut {
    pub(crate) status: String,
    pub(crate) pdf_url: Option<String>,
    pub(crate) log: String,
    pub(crate) lines: Vec<String>,
    /// The dependency a finished run lacked, and why.
    pub(crate) missing: Option<maleficium_structure::MissingDependency>,
    /// The phase the run is in (or last reached) and the files it downloaded.
    pub(crate) progress: core::Progress,
}

/// The `paper` result for one action, verbatim: `start` the job id and main
/// file, `poll` the job's status and lines so far, `cancel` what stopped,
/// `diagnostics` the last compile's errors and warnings (compiled:false with
/// empty diagnostics before any compile), `prechecks` the
/// blockers before compiling, `readiness` the offline state, `output` the
/// compiled pdf's stamp (or null), `log` the engine log tail.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub(crate) enum PaperOut {
    Started(CompileRunOut),
    Polled(CompilePollOut),
    Cancelled(CancelOut),
    Diagnostics(core::structure::Diagnostics),
    Prechecks(core::structure::Precheck),
    Readiness(maleficium_events::OfflineReadiness),
    Stamped(OutputStampOut),
    Logged(TextOut),
}

// An untagged union has no object schema of its own; name the object shape
// explicitly so `opencode mcp list` keeps accepting the server.
impl schemars::JsonSchema for PaperOut {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "PaperOut".into()
    }
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "object",
            "description": "Per-action result, verbatim: `start` returns the job id and main file, `poll` the job's status and lines, `cancel` what stopped, `diagnostics` the last compile's errors, `prechecks` the blockers, `readiness` the offline state, `output` the pdf stamp or null, `log` the engine log tail.",
        })
    }
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct OutputStampOut {
    pub(crate) stamp: Option<core::OutputStamp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ExportReadAction {
    Stamp,
    Status,
    Cancel,
}

impl<'de> Deserialize<'de> for ExportReadAction {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        match s.as_str() {
            "stamp" => Ok(Self::Stamp),
            "status" => Ok(Self::Status),
            "cancel" => Ok(Self::Cancel),
            other => Err(serde::de::Error::custom(unknown_action(
                other,
                &["stamp", "status", "cancel"],
            ))),
        }
    }
}

/// Unknown fields are refused: the read takes a project, a main file and an
/// action, nothing that could approve, fetch or write.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ExportReadParams {
    pub(crate) root_id: String,
    pub(crate) action: ExportReadAction,
    /// Required iff action is stamp or status.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "core::fs::de::rel_opt"
    )]
    #[schemars(with = "Option<String>")]
    pub(crate) main_rel: Option<Utf8UnixPathBuf>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct ExportStatusOut {
    /// Whether a previous compile left a pdf for the main file.
    pub(crate) fresh: bool,
}

/// The `export_read` result for one action, verbatim: `stamp` the pdf's
/// stamp (or null), `status` whether a pdf waits, `cancel` what stopped.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub(crate) enum ExportReadOut {
    Stamp(OutputStampOut),
    Status(ExportStatusOut),
    Cancelled(CancelOut),
}

// An untagged union has no object schema of its own; name the object shape
// explicitly so `opencode mcp list` keeps accepting the server.
impl schemars::JsonSchema for ExportReadOut {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "ExportReadOut".into()
    }
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "object",
            "description": "Per-action result, verbatim: `stamp` returns the pdf's stamp or null, `status` whether a pdf waits, `cancel` what stopped.",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ScaffoldAction {
    List,
    Create,
    AddInteractivePackage,
}

impl<'de> Deserialize<'de> for ScaffoldAction {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        match s.as_str() {
            "list" => Ok(Self::List),
            "create" => Ok(Self::Create),
            "add_interactive_package" => Ok(Self::AddInteractivePackage),
            other => Err(serde::de::Error::custom(unknown_action(
                other,
                &["list", "create", "add_interactive_package"],
            ))),
        }
    }
}

/// Unknown fields are refused: a scaffold call names an action and the
/// template or project it needs, nothing that could approve, fetch or write
/// elsewhere. Templates are global and `create` takes an absolute parent
/// folder; only `add_interactive_package` names a session root.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ScaffoldParams {
    pub(crate) action: ScaffoldAction,
    /// A template id from `list` (or "welcome"). Required iff action is create.
    pub(crate) template: Option<String>,
    /// Absolute folder the new project goes in. Required iff action is create.
    pub(crate) parent_dir: Option<String>,
    /// The new project's folder name. Required iff action is create.
    pub(crate) name: Option<String>,
    /// The granted project. Required iff action is add_interactive_package.
    pub(crate) root_id: Option<String>,
    /// The main file the package goes beside. Required iff action is
    /// add_interactive_package.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "core::fs::de::rel_opt"
    )]
    #[schemars(with = "Option<String>")]
    pub(crate) main_rel: Option<Utf8UnixPathBuf>,
}

/// The `scaffold` result for one action, verbatim: `list` the templates,
/// `create` the new project, `add_interactive_package` the path it wrote.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub(crate) enum ScaffoldOut {
    List(core::templates::TemplateList),
    Created(core::templates::Created),
    Added(PathOut),
}

// An untagged union has no object schema of its own; name the object shape
// explicitly so `opencode mcp list` keeps accepting the server.
impl schemars::JsonSchema for ScaffoldOut {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "ScaffoldOut".into()
    }
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "object",
            "description": "Per-action result, verbatim: `list` returns the templates, `create` returns the new project, `add_interactive_package` returns the root-relative path it wrote.",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WidgetAction {
    List,
    Status,
    Check,
}

impl<'de> Deserialize<'de> for WidgetAction {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        match s.as_str() {
            "list" => Ok(Self::List),
            "status" => Ok(Self::Status),
            "check" => Ok(Self::Check),
            other => Err(serde::de::Error::custom(unknown_action(
                other,
                &["list", "status", "check"],
            ))),
        }
    }
}

/// Unknown fields are refused: there is no approval argument for an agent
/// to pass, so an `approve` (or anything like it) is an error. A widget
/// call names a project, an action and the main file that action reads;
/// only `check` names one widget, as `list` lists it.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct WidgetParams {
    pub(crate) root_id: String,
    pub(crate) action: WidgetAction,
    #[serde(deserialize_with = "core::fs::de::rel")]
    #[schemars(with = "String")]
    pub(crate) main_rel: Utf8UnixPathBuf,
    /// Required iff action is check: the widget id, as `list` lists it.
    pub(crate) widget: Option<String>,
}

/// The `widget` result for one action, verbatim: `list` the widgets in
/// document order, `status` the approval state of each, `check` whether one
/// widget may run (or approval_required as a normal result).
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub(crate) enum WidgetOut {
    Listed(core::widgets::WidgetList),
    Status(Box<core::widget_approval::WidgetsStatus>),
    Checked(Box<WidgetCheckOut>),
}

// An untagged union has no object schema of its own; name the object shape
// explicitly so `opencode mcp list` keeps accepting the server.
impl schemars::JsonSchema for WidgetOut {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "WidgetOut".into()
    }
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "object",
            "description": "Per-action result, verbatim: `list` returns the widgets, `status` their approval state, `check` whether one widget may run.",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RuntimeReadAction {
    Scaffold,
    Validate,
    Render,
}

impl<'de> Deserialize<'de> for RuntimeReadAction {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        match s.as_str() {
            "scaffold" => Ok(Self::Scaffold),
            "validate" => Ok(Self::Validate),
            "render" => Ok(Self::Render),
            other => Err(serde::de::Error::custom(unknown_action(
                other,
                &["scaffold", "validate", "render"],
            ))),
        }
    }
}

/// Unknown fields are refused: a runtime read names an action and the draft
/// or package it needs, nothing that could approve or install.
/// `scaffold` takes a name and an optional `extends` or `kit`, never a
/// session root: drafts are global. `validate` and `render` take the
/// package ref, and with it the project's installed copy, without it the
/// library's; `render` adds the options, size and colour set to draw with.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct RuntimeReadParams {
    pub(crate) action: RuntimeReadAction,
    /// Required iff action is scaffold: the new draft's name (`<name>` of
    /// `<name>@1`).
    pub(crate) name: Option<String>,
    /// Iff action is scaffold: a built-in to layer the draft on (`chart@1`,
    /// `model@1`, `plotly@1`): the draft inherits all of it and replaces
    /// the files it adds.
    pub(crate) extends: Option<String>,
    /// Iff action is scaffold, without extends: m-kit modules to pin,
    /// comma-separated (`scales,axes,controls`).
    pub(crate) kit: Option<String>,
    /// Required iff action is validate or render: the package ref
    /// (`<name>@<major>`).
    pub(crate) reference: Option<String>,
    /// Iff action is validate or render: with it, the project's installed
    /// copy; without it, the user library's.
    pub(crate) root_id: Option<String>,
    /// Iff action is render: option values as a JSON object
    /// (`{"caption":"Orbit"}`), bound as the paper binds them.
    pub(crate) options: Option<String>,
    /// Iff action is render: the frame, `WxH` CSS pixels (default 640x400).
    pub(crate) size: Option<String>,
    /// Iff action is render: draw in the dark colour set.
    pub(crate) dark: Option<bool>,
}

/// The `runtime_read` result for one action, verbatim: `scaffold` the new
/// draft's reference and path, `validate` the package's errors and
/// warnings, `render` the written PNG (also returned as an image).
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub(crate) enum RuntimeReadOut {
    Scaffolded(RuntimeScaffoldOut),
    Validated(RuntimeValidateOut),
    Rendered(RuntimeRenderOut),
}

// An untagged union has no object schema of its own; name the object shape
// explicitly so `opencode mcp list` keeps accepting the server.
impl schemars::JsonSchema for RuntimeReadOut {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "RuntimeReadOut".into()
    }
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "object",
            "description": "Per-action result, verbatim: `scaffold` returns the draft's reference and path, `validate` returns its errors and warnings, `render` the PNG's path and size (the image itself rides as content).",
        })
    }
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct RuntimeScaffoldOut {
    pub(crate) reference: String,
    /// Absolute path of the draft folder in the user library.
    pub(crate) path: String,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct RuntimeRenderOut {
    pub(crate) reference: String,
    /// Absolute path of the PNG, in the app's scratch folder.
    pub(crate) path: String,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) dark: bool,
}

// Flatten keeps the wire shape (`status` at top level) as an object schema.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct WidgetCheckOut {
    #[serde(flatten)]
    pub status: core::widget_approval::WidgetApprovalStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PresenceAction {
    Windows,
    RequestOpen,
}

impl<'de> Deserialize<'de> for PresenceAction {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        match s.as_str() {
            "windows" => Ok(Self::Windows),
            "request_open" => Ok(Self::RequestOpen),
            other => Err(serde::de::Error::custom(unknown_action(
                other,
                &["windows", "request_open"],
            ))),
        }
    }
}

/// Unknown fields are refused: a presence call names an action and the
/// prompt it needs, nothing that could approve, fetch or write. No session
/// root: windows are the user's, not the session's.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct PresenceParams {
    pub(crate) action: PresenceAction,
    /// The project folder, absolute. Required iff action is request_open.
    pub(crate) project: Option<String>,
    /// Iff action is request_open: a file in it to show.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "core::fs::de::rel_opt"
    )]
    #[schemars(with = "Option<String>")]
    pub(crate) file: Option<Utf8UnixPathBuf>,
    /// Iff action is request_open: the window to ask (from windows);
    /// needed when several are open.
    pub(crate) pid: Option<u64>,
    /// Iff action is request_open: how long to wait for the user's answer,
    /// in ms (default 30000, at most 120000). 0 returns at once.
    pub(crate) wait_ms: Option<u64>,
}

/// The `presence` result for one action, verbatim: `windows` the open
/// windows and what to do, `request_open` the ask and its outcome.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub(crate) enum PresenceOut {
    Windows(AppWindowsOut),
    Asked(AppRequestOpenOut),
}

// An untagged union has no object schema of its own; name the object shape
// explicitly so `opencode mcp list` keeps accepting the server.
impl schemars::JsonSchema for PresenceOut {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "PresenceOut".into()
    }
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "object",
            "description": "Per-action result, verbatim: `windows` returns the open windows and what to do, `request_open` returns the ask and its outcome.",
        })
    }
}

/// Unknown fields are refused: an introspection names a tool, nothing more.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct DescribeParams {
    /// A tool name, e.g. `structure` or `sync_view`.
    pub(crate) cluster: String,
    /// One of the cluster's actions, e.g. `outline`.
    pub(crate) action: Option<String>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct DescribeOut {
    pub(crate) cluster: String,
    pub(crate) action: Option<String>,
    pub(crate) description: String,
    pub(crate) input_schema: serde_json::Value,
    pub(crate) hints: Vec<String>,
    pub(crate) examples: Vec<serde_json::Value>,
    /// How calls thread state: the tokens, confirms and batches to keep.
    pub(crate) token_flow: String,
    /// The reference a cluster's work needs beyond its calls: for
    /// runtime_read, the runtime contract and the kit's module API
    /// (docs/RUNTIMES.md, docs/KIT.md); for widget, the paper side
    /// (docs/INTERACTIVE-PAPERS.md).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) docs: Option<String>,
}

/// One running Maleficium window and what it holds.
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct AppWindow {
    pub(crate) pid: u32,
    /// The open project folder (absolute); absent when none is open.
    pub(crate) project: Option<String>,
    /// The document's main file, relative to the project.
    #[schemars(with = "Option<String>")]
    pub(crate) main_rel: Option<Utf8UnixPathBuf>,
    /// The file in the user's editor, relative to the project.
    #[schemars(with = "Option<String>")]
    pub(crate) active_rel: Option<Utf8UnixPathBuf>,
    /// The root id this server already granted for the project, if any.
    pub(crate) root_id: Option<String>,
    /// The open request this window holds, if any: waiting (no outcome),
    /// opened or dismissed.
    pub(crate) request: Option<serde_json::Value>,
    /// Unix ms of the window's last update (a heartbeat every 30 s).
    pub(crate) updated_ms: u64,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct AppRequestOpenOut {
    pub(crate) request_id: String,
    pub(crate) pid: u32,
    pub(crate) project: String,
    #[schemars(with = "Option<String>")]
    pub(crate) file: Option<Utf8UnixPathBuf>,
    /// `opened`, `dismissed`, or `waiting` (the user has not answered yet).
    pub(crate) outcome: String,
    /// What to do next.
    pub(crate) hint: String,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct AppWindowsOut {
    /// Running windows, most recently active first.
    pub(crate) windows: Vec<AppWindow>,
    /// What to do with them.
    pub(crate) hint: String,
}

/// Unknown fields are refused: the install copies one validated draft,
/// and nothing it takes could approve or revoke.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct RuntimeInstallParams {
    /// The project to install into.
    pub(crate) root_id: String,
    /// The library draft's ref (`<name>@<major>`).
    pub(crate) reference: String,
    /// Swap out a different copy already at `runtimes/<ref>/`.
    pub(crate) replace: Option<bool>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct RuntimeInstallOut {
    pub(crate) reference: String,
    /// The project-relative folder: `runtimes/<ref>`.
    #[schemars(with = "String")]
    pub(crate) path: Utf8UnixPathBuf,
    pub(crate) files: usize,
    /// `installed`, `replaced`, or `unchanged` (already exactly these files).
    pub(crate) outcome: String,
    /// Whether this copy may run now: the user approved this exact content
    /// before, or auto-approval covers it.
    pub(crate) approved: bool,
    /// The user's auto-approval setting for this project.
    pub(crate) auto_approve: bool,
    /// True when the user has to approve it in the app: ask them to.
    pub(crate) ask_user: bool,
    /// What happens next, written for the agent to act on or relay.
    pub(crate) hint: String,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct RuntimeValidateOut {
    pub(crate) reference: String,
    pub(crate) path: String,
    pub(crate) valid: bool,
    pub(crate) errors: Vec<String>,
    pub(crate) warnings: Vec<String>,
    pub(crate) manifest: Option<serde_json::Value>,
}

/// The write half of an export: which file the action writes, and where.
/// `preview` and `open` write the single-file bundle to a scratch folder
/// under the app data dir (never the project); `open` then hands that path
/// to the OS browser, like the app's Preview in Browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ExportWriteAction {
    Pdf,
    Zip,
    Bundle,
    Preview,
    Open,
}

impl<'de> Deserialize<'de> for ExportWriteAction {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        match s.as_str() {
            "pdf" => Ok(Self::Pdf),
            "zip" => Ok(Self::Zip),
            "bundle" => Ok(Self::Bundle),
            "preview" => Ok(Self::Preview),
            "open" => Ok(Self::Open),
            other => Err(serde::de::Error::custom(unknown_action(
                other,
                &["pdf", "zip", "bundle", "preview", "open"],
            ))),
        }
    }
}

/// Unknown fields are refused: the export has no approval argument for an
/// agent to pass, so an `approved_fetch` (or anything like it) is an error,
/// not something quietly ignored.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ExportWriteParams {
    pub(crate) root_id: String,
    pub(crate) action: ExportWriteAction,
    /// Required iff action is pdf, bundle, preview or open.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "core::fs::de::rel_opt"
    )]
    #[schemars(with = "Option<String>")]
    pub(crate) main_rel: Option<Utf8UnixPathBuf>,
    /// Required iff action is pdf, zip or bundle: the absolute path outside
    /// the project to write (a new or empty folder for folder and hosted, the
    /// file to write for pdf, zip and single-file).
    pub(crate) dest: Option<String>,
    /// Required iff action is bundle.
    pub(crate) profile: Option<maleficium_events::BundleProfile>,
    /// Single-file warning threshold in bytes; default 50 MiB (bundle only).
    pub(crate) size_cap_bytes: Option<u64>,
}

/// The `export_write` result for one action, verbatim: `pdf` and `zip` the
/// file written, `bundle` and `open` the bundle written, `preview` the
/// scratch path to open.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub(crate) enum ExportWriteOut {
    Exported(core::export::Exported),
    Bundle(core::bundle::BundleExported),
    Preview(PreviewBundleOut),
}

// Same object-shape naming as `SearchOut`: the union serializes as the
// bare per-action record.
impl schemars::JsonSchema for ExportWriteOut {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "ExportWriteOut".into()
    }
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "object",
            "description": "Per-action result, verbatim: `pdf` and `zip` return the file written, `bundle` and `open` the bundle written, `preview` the scratch path.",
        })
    }
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct PreviewBundleOut {
    /// Absolute path of the single-file bundle's index.html, outside the project.
    pub(crate) path: String,
    pub(crate) bytes: u64,
    pub(crate) widgets: u32,
    pub(crate) warnings: Vec<core::bundle::BundleWarning>,
    /// How to view it: nothing was opened.
    pub(crate) hint: String,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct CancelOut {
    pub(crate) status: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SyncViewAction {
    Forward,
    Inverse,
    Snippet,
}

impl<'de> Deserialize<'de> for SyncViewAction {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        match s.as_str() {
            "forward" => Ok(Self::Forward),
            "inverse" => Ok(Self::Inverse),
            "snippet" => Ok(Self::Snippet),
            other => Err(serde::de::Error::custom(unknown_action(
                other,
                &["forward", "inverse", "snippet"],
            ))),
        }
    }
}

/// Unknown fields are refused: a view call names a project, an action and
/// the target that action needs, nothing more.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct SyncViewParams {
    pub(crate) root_id: String,
    pub(crate) action: SyncViewAction,
    #[serde(deserialize_with = "core::fs::de::rel")]
    #[schemars(with = "String")]
    pub(crate) main_rel: Utf8UnixPathBuf,
    /// Iff action is forward, or the line target of snippet: with `line`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "core::fs::de::rel_opt"
    )]
    #[schemars(with = "Option<String>")]
    pub(crate) tex_rel: Option<Utf8UnixPathBuf>,
    /// Iff action is forward, or the line target of snippet: with `tex_rel`.
    pub(crate) line: Option<u64>,
    /// Or the label target of snippet.
    pub(crate) label: Option<String>,
    /// Iff action is inverse, or the page target of snippet.
    pub(crate) page: Option<u64>,
    /// Iff action is inverse: the horizontal PDF point (defaults to 0).
    pub(crate) x: Option<f32>,
    /// Iff action is inverse: the vertical PDF point (defaults to 0).
    pub(crate) y: Option<f32>,
    /// Snippet only: also return the region as a PNG (default false:
    /// images cost context).
    pub(crate) with_image: Option<bool>,
}

impl SyncViewParams {
    pub(crate) fn target(&self) -> Result<core::snippet::Target, String> {
        use core::snippet::Target;
        match (&self.tex_rel, self.line, &self.label, self.page) {
            (Some(tex_rel), Some(line), None, None) => Ok(Target::Line {
                tex_rel: tex_rel.clone(),
                line: narrow_u32(line, "line")?,
            }),
            (None, None, Some(label), None) => Ok(Target::Label {
                label: label.clone(),
            }),
            (None, None, None, Some(page)) => Ok(Target::Page {
                page: narrow_u32(page, "page")?,
            }),
            _ => Err("give exactly one target: tex_rel with line, or label, or page".to_string()),
        }
    }

    /// The per-action extras the schema cannot see die here, before the
    /// project is touched.
    pub(crate) fn reject(&self, names: &[(&str, bool)], action: &str) -> Result<(), String> {
        for (name, set) in names {
            if *set {
                return Err(format!(
                    "{action} takes no `{name}` (pass it under the action that needs it)"
                ));
            }
        }
        Ok(())
    }
}

/// Marker for sync_view's per-action record, verbatim: `forward` the
/// SyncTeX hit, `inverse` the source position, `snippet` the region (plus a
/// PNG when asked).
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct SyncViewOut {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SyncRenderAction {
    Render,
}

impl<'de> Deserialize<'de> for SyncRenderAction {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        match s.as_str() {
            "render" => Ok(Self::Render),
            other => Err(serde::de::Error::custom(unknown_action(other, &["render"]))),
        }
    }
}

/// Unknown fields are refused: a re-render names a project and a page,
/// nothing more.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct SyncRenderParams {
    pub(crate) root_id: String,
    pub(crate) action: SyncRenderAction,
    #[serde(deserialize_with = "core::fs::de::rel")]
    #[schemars(with = "String")]
    pub(crate) main_rel: Utf8UnixPathBuf,
    /// The page to render (1-based).
    pub(crate) page: u64,
    /// Crop to a full-width band around this region (pdf points from the
    /// page's top left); omit for the whole page.
    pub(crate) region: Option<core::snippet::Region>,
    /// Pixels per point before the size caps (default 2, clamped to 0.5..3).
    pub(crate) scale: Option<f32>,
}

/// Marker for sync_render's `render` record: the page re-rendered as a PNG.
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct SyncRenderOut {}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct DeleteOut {
    pub(crate) trash_path: String,
}

/// A u64 param narrowed for the core, which counts lines, columns, pages
/// and pids in u32.
pub(crate) fn narrow_u32(value: u64, name: &str) -> Result<u32, String> {
    u32::try_from(value).map_err(|_| format!("`{name}` is out of range"))
}

/// Edit distance over action names, for did-you-mean suggestions.
pub(crate) fn edit_distance(a: &str, b: &str) -> usize {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, &ca) in a.iter().enumerate() {
        let mut prev = i;
        row[0] = i + 1;
        for (j, &cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            let next = (row[j + 1] + 1).min((row[j] + 1).min(prev + cost));
            prev = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()]
}

/// The closest valid action name within distance 2, if any.
pub(crate) fn did_you_mean<'a>(got: &str, valid: &[&'a str]) -> Option<&'a str> {
    valid
        .iter()
        .copied()
        .filter(|v| edit_distance(got, v) <= 2)
        .min_by_key(|v| edit_distance(got, v))
}

pub(crate) fn unknown_action(got: &str, valid: &[&str]) -> String {
    let mut msg = format!(
        "unknown action `{got}`; valid actions: [{}]",
        valid.join(", ")
    );
    if let Some(s) = did_you_mean(got, valid) {
        msg.push_str(&format!("; did you mean `{s}`?"));
    }
    msg
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SearchAction {
    Search,
    FindFiles,
}

impl<'de> Deserialize<'de> for SearchAction {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        match s.as_str() {
            "search" => Ok(Self::Search),
            "find_files" => Ok(Self::FindFiles),
            other => Err(serde::de::Error::custom(unknown_action(
                other,
                &["search", "find_files"],
            ))),
        }
    }
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct SearchParams {
    pub(crate) root_id: String,
    pub(crate) action: SearchAction,
    /// Required iff action == search. Literal text, or regex when `regex`.
    pub(crate) pattern: Option<String>,
    /// Required iff action == find_files. Fuzzy-name query string.
    pub(crate) query: Option<String>,
    pub(crate) regex: Option<bool>,
    pub(crate) case_sensitive: Option<bool>,
    pub(crate) whole_word: Option<bool>,
    /// Files reachable from this main file rank first (search only).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "core::fs::de::rel_opt"
    )]
    #[schemars(with = "Option<String>")]
    pub(crate) main_rel: Option<Utf8UnixPathBuf>,
    /// Hit cap. Defaults: 1000 (search), 50 (find_files).
    pub(crate) max: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ReplaceAction {
    Preview,
    Apply,
    Undo,
}

impl<'de> Deserialize<'de> for ReplaceAction {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        match s.as_str() {
            "preview" => Ok(Self::Preview),
            "apply" => Ok(Self::Apply),
            "undo" => Ok(Self::Undo),
            other => Err(serde::de::Error::custom(unknown_action(
                other,
                &["preview", "apply", "undo"],
            ))),
        }
    }
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReplaceParams {
    pub(crate) root_id: String,
    pub(crate) action: ReplaceAction,
    /// Required iff preview. Same pattern and flags as `search`; no cap.
    pub(crate) pattern: Option<String>,
    /// Required iff preview. `$1` / `${name}` expand under regex=true.
    pub(crate) replacement: Option<String>,
    pub(crate) regex: Option<bool>,
    pub(crate) case_sensitive: Option<bool>,
    pub(crate) whole_word: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "core::fs::de::rel_opt"
    )]
    #[schemars(with = "Option<String>")]
    pub(crate) main_rel: Option<Utf8UnixPathBuf>,
    /// Required iff apply. The token from `preview`.
    pub(crate) token: Option<String>,
    /// Required iff undo. The batch id from `apply`.
    pub(crate) batch: Option<String>,
}

/// The `search` result for one action, verbatim: `search` returns the hit
/// list, `find_files` the file list.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub(crate) enum SearchOut {
    Hits(maleficium_index::search::SearchResult),
    Files(FindFilesOut),
}

// An untagged union has no object schema of its own; name the object shape
// explicitly so `opencode mcp list` keeps accepting the server.
impl schemars::JsonSchema for SearchOut {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "SearchOut".into()
    }
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "object",
            "description": "Per-action result, verbatim: `search` returns the hit list, `find_files` returns the file list.",
        })
    }
}

/// The `replace` result for one action, verbatim: `preview` the plan plus
/// token, `apply` the batch plus files written, `undo` the files restored.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub(crate) enum ReplaceOut {
    Preview(maleficium_index::replace::ReplacePreview),
    Applied(maleficium_index::replace::ReplaceApplied),
    Undone(ReplaceUndoOut),
}

// Same object-shape naming as `SearchOut`: the union serializes as the
// bare per-action record.
impl schemars::JsonSchema for ReplaceOut {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "ReplaceOut".into()
    }
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "object",
            "description": "Per-action result, verbatim: `preview` returns the plan plus token, `apply` the batch plus files written, `undo` the files restored.",
        })
    }
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct ReplaceUndoOut {
    pub(crate) restored: Vec<maleficium_events::BatchFile>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct DefinitionOut {
    /// `None` when nothing referable sits at the position.
    pub(crate) lookup: Option<maleficium_index::definition::Lookup>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct FindFilesOut {
    pub(crate) files: Vec<maleficium_index::search::FileMatch>,
}
