//! The tool implementations: helpers on `Maleficium` and the single
//! `#[tool_router]` block.

use rmcp::{
    handler::server::wrapper::{Json, Parameters},
    tool, tool_router,
};
use typed_path::Utf8UnixPath;

use maleficium_core as core;

use crate::Maleficium;
use crate::describe::*;
use crate::params::*;
use crate::views::*;

pub(crate) fn path_string(p: std::path::PathBuf) -> String {
    p.to_string_lossy().to_string()
}

/// One event per tool call, actor `agent`, through the shared writer. The
/// call name and its outcome are the payload; a dropped log write never
/// fails the tool.
pub(crate) fn mcp_event<T>(tool: &str, r: &Result<T, String>) -> maleficium_events::BusEvent {
    use maleficium_events::{Actor, AppEvent, BusEvent, EventKind, EventScope};
    let (ok, error) = match r {
        Ok(_) => (true, None),
        Err(e) => (false, Some(e.chars().take(200).collect())),
    };
    BusEvent {
        at: core::eventlog::now_ms(),
        scope: EventScope::App,
        kind: if ok {
            EventKind::Success
        } else {
            EventKind::Error
        },
        actor: Actor::Agent,
        message: if ok {
            format!("mcp {tool} ok")
        } else {
            format!("mcp {tool} failed")
        },
        event: AppEvent::McpCall {
            tool: tool.to_string(),
            ok,
            error,
        },
    }
}

impl Maleficium {
    /// The bundle domain event is best-effort observability: the export
    /// already ran, so a dropped log write is noted here and never fails
    /// the tool.
    fn log_bundle_event(
        main_rel: &Utf8UnixPath,
        profile: maleficium_events::BundleProfile,
        r: &Result<core::bundle::BundleExported, String>,
    ) {
        if core::eventlog::append(std::slice::from_ref(&core::bundle::event(
            main_rel,
            profile,
            r,
            maleficium_events::Actor::Agent,
        )))
        .is_err()
        {
            // Nothing to fall back to: the log line is lost, the export stands.
        }
    }

    fn tool<T>(&self, name: &str, f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        let r = f();
        let _ = core::eventlog::append(std::slice::from_ref(&mcp_event(name, &r)));
        r
    }

    /// A render action's request: the package folder (the library draft,
    /// or the project's installed copy with `root_id`), its options, and a
    /// PNG path in the app's scratch folder that each render of this
    /// reference and colour set overwrites.
    fn runtime_render_request(
        &self,
        p: &RuntimeReadParams,
        reference: &str,
    ) -> Result<core::widgets::poster::RuntimeRenderRequest, String> {
        if !core::runtimes::valid_ref(reference) {
            return Err(format!(
                "runtime `{reference}` is not <name>@<major> (or names a reserved runtime)"
            ));
        }
        let package = match &p.root_id {
            Some(root_id) => {
                let dir = core::session_root(&self.cx, root_id)?
                    .join(core::runtimes::RUNTIMES_DIR)
                    .join(reference);
                if !dir.is_dir() {
                    return Err(core::widget_approval::not_installed(reference));
                }
                dir
            }
            None => {
                let dir = core::runtime_author::library_dir().join(reference);
                if !dir.is_dir() {
                    return Err(format!(
                        "runtime {reference}: not in the library (scaffold it first)"
                    ));
                }
                dir
            }
        };
        let options = match p.options.as_deref() {
            None => serde_json::Map::new(),
            Some(text) => serde_json::from_str(text).map_err(|e| {
                format!(
                    "options is a JSON object of option values, e.g. {{\"caption\":\"Orbit\"}}: {e}"
                )
            })?,
        };
        let (width, height) = match p.size.as_deref() {
            Some(s) => core::widgets::params::size(s)?,
            None => core::widgets::poster::RENDER_DEFAULT_SIZE,
        };
        let dark = p.dark.unwrap_or(false);
        let dir = core::data_base_dir().join("runtime-renders");
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        let set = if dark { "dark" } else { "light" };
        Ok(core::widgets::poster::RuntimeRenderRequest {
            reference: reference.to_string(),
            package: path_string(package),
            options,
            width,
            height,
            dark,
            out_path: path_string(dir.join(format!("{reference}-{set}.png"))),
            timeout_ms: None,
        })
    }

    async fn tool_async<T>(
        &self,
        name: &str,
        f: impl std::future::Future<Output = Result<T, String>>,
    ) -> Result<T, String> {
        let r = f.await;
        let _ = core::eventlog::append(std::slice::from_ref(&mcp_event(name, &r)));
        r
    }
}

#[tool_router(vis = "pub(crate)")]
impl Maleficium {
    #[tool(
        description = "Grant or inspect a session project root: call it first so later tools stay inside the user's project. `grant` registers an absolute folder as root_id and returns its path; `info` shows the folder already granted as root_id.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    pub(crate) fn session(
        &self,
        Parameters(p): Parameters<SessionParams>,
    ) -> Result<Json<PathOut>, String> {
        self.tool("session", || match p.action {
            SessionAction::Grant => {
                let root = p.root.as_deref().ok_or_else(|| {
                    "grant requires `root`: the absolute project folder to grant as this root"
                        .to_string()
                })?;
                let path = path_string(core::grant_root(&self.cx, &p.root_id, root)?);
                Ok(Json(PathOut { path }))
            }
            SessionAction::Info => {
                if p.root.is_some() {
                    return Err(
                        "info takes no `root`: it shows the folder already granted as this root"
                            .to_string(),
                    );
                }
                let path = path_string(core::session_root(&self.cx, &p.root_id)?);
                Ok(Json(PathOut { path }))
            }
        })
    }

    #[tool(
        description = "Read a project file or list one directory level: the read half of working in a granted root. `read` returns a file as UTF-8 text; `list` lists one level, with rel defaulting to the root. Both stay inside the root: escapes are refused.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    pub(crate) fn file(
        &self,
        Parameters(p): Parameters<FileParams>,
    ) -> Result<Json<FileOut>, String> {
        self.tool("file", || match p.action {
            FileAction::Read => {
                let rel = p.rel.as_deref().ok_or_else(|| {
                    "read requires `rel`: the project-relative file to read".to_string()
                })?;
                let text = core::read_text(&self.cx, &p.root_id, rel)?;
                Ok(Json(FileOut::Text(TextOut { text })))
            }
            FileAction::List => {
                let entries =
                    core::list_dir(&self.cx, &p.root_id, p.rel.as_deref().unwrap_or("."))?
                        .into_iter()
                        .map(|e| EntryOut {
                            name: e.name,
                            entry_type: e.entry_type,
                        })
                        .collect();
                Ok(Json(FileOut::Listing(ListOut { entries })))
            }
        })
    }

    #[tool(
        description = "Compile main_rel and read back everything about the run, in one place. `start` begins a job (defaulting to the app's main file when main_rel is absent) and returns its job id; `poll` waits for or reports the running job's lines so far; `cancel` stops a running job. `diagnostics`, `prechecks`, `readiness`, `output` and `log` read the last run's errors, pre-compile blockers, offline state, pdf stamp and engine log tail without compiling. `diagnostics` before any compile returns compiled:false with empty diagnostics; run `start` then `poll` first.",
        meta = ui_meta(Some(COMPILE_VIEW_URI), &["model", "app"])
    ,
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = true)
    )]
    pub(crate) async fn paper(
        &self,
        Parameters(p): Parameters<PaperParams>,
    ) -> Result<Json<PaperOut>, String> {
        self.tool_async("paper", async {
            match p.action {
                PaperAction::Start => {
                    if p.job_id.is_some() {
                        return Err(
                            "start takes no `job_id`: it begins a job and returns one".to_string(),
                        );
                    }
                    if p.tail_lines.is_some() {
                        return Err(
                            "start takes no `tail_lines`: it begins a job; `poll` reports its lines"
                                .to_string(),
                        );
                    }
                    if p.wait_ms.is_some() {
                        return Err(
                            "start takes no `wait_ms`: it begins a job; `poll` waits on it".to_string(),
                        );
                    }
                    if p.max.is_some() {
                        return Err(
                            "start takes no `max`: it begins a job; `diagnostics` caps its rows"
                                .to_string(),
                        );
                    }
                    let root_id = p.root_id.as_deref().ok_or_else(|| {
                        "start requires `root_id`: the granted project to compile".to_string()
                    })?;
                    let rel = match p.main_rel {
                        Some(r) => r,
                        None => {
                            let resolved = core::mainfile::resolve(&self.cx, root_id, None)?;
                            let abs = resolved
                                .main
                                .ok_or_else(|| format!("no main file resolved for root {root_id}"))?;
                            let root = core::session_root(&self.cx, root_id)?;
                            std::path::Path::new(&abs)
                                .strip_prefix(&root)
                                .map_err(|_| format!("resolved main file is outside the project: {abs}"))?
                                .to_string_lossy()
                                .to_string()
                        }
                    };
                    let job_id = core::run_job(
                        &self.cx,
                        root_id,
                        Utf8UnixPath::new(&rel),
                        p.networked.unwrap_or(false),
                        core::compile::COMPILE_TIMEOUT_SECS,
                    )?;
                    Ok(Json(PaperOut::Started(CompileRunOut {
                        job_id,
                        main_rel: rel,
                    })))
                }
                PaperAction::Poll => {
                    for (name, set) in [
                        ("root_id", p.root_id.is_some()),
                        ("main_rel", p.main_rel.is_some()),
                        ("networked", p.networked.is_some()),
                        ("max", p.max.is_some()),
                    ] {
                        if set {
                            return Err(format!(
                                "poll takes only `job_id` with `tail_lines` and `wait_ms`; remove `{name}`"
                            ));
                        }
                    }
                    let job_id = p.job_id.as_deref().ok_or_else(|| {
                        "poll requires `job_id`: the job id from `start`".to_string()
                    })?;
                    let tail = p.tail_lines.unwrap_or(50);
                    let wait =
                        std::time::Duration::from_millis(p.wait_ms.unwrap_or(0).min(MAX_POLL_WAIT_MS));
                    let deadline = tokio::time::Instant::now() + wait;
                    let mut r = core::poll_job(&self.cx, job_id, tail)?;
                    while r.status == core::JobStatus::Running
                        && tokio::time::Instant::now() < deadline
                    {
                        tokio::time::sleep_until(deadline.min(tokio::time::Instant::now() + POLL_STEP))
                            .await;
                        r = core::poll_job(&self.cx, job_id, tail)?;
                    }
                    Ok(Json(PaperOut::Polled(CompilePollOut {
                        status: r.status.as_str().to_string(),
                        pdf_url: r.pdf_url,
                        log: r.log,
                        lines: r.lines,
                        missing: r.missing,
                        progress: r.progress,
                    })))
                }
                PaperAction::Cancel => {
                    for (name, set) in [
                        ("root_id", p.root_id.is_some()),
                        ("main_rel", p.main_rel.is_some()),
                        ("networked", p.networked.is_some()),
                        ("tail_lines", p.tail_lines.is_some()),
                        ("wait_ms", p.wait_ms.is_some()),
                        ("max", p.max.is_some()),
                    ] {
                        if set {
                            return Err(format!(
                                "cancel takes only `job_id`; remove `{name}`"
                            ));
                        }
                    }
                    let job_id = p.job_id.as_deref().ok_or_else(|| {
                        "cancel requires `job_id`: the job id from `start`".to_string()
                    })?;
                    let status = core::cancel_job(&self.cx, job_id)?;
                    Ok(Json(PaperOut::Cancelled(CancelOut { status })))
                }
                PaperAction::Diagnostics => {
                    for (name, set) in [
                        ("job_id", p.job_id.is_some()),
                        ("networked", p.networked.is_some()),
                        ("tail_lines", p.tail_lines.is_some()),
                        ("wait_ms", p.wait_ms.is_some()),
                    ] {
                        if set {
                            return Err(format!(
                                "diagnostics takes only `root_id`, `main_rel` and `max`; remove `{name}`"
                            ));
                        }
                    }
                    let root_id = p.root_id.as_deref().ok_or_else(|| {
                        "diagnostics requires `root_id`: the granted project to read".to_string()
                    })?;
                    let main_rel = p.main_rel.as_deref().ok_or_else(|| {
                        "diagnostics requires `main_rel`: the main file whose last compile to read"
                            .to_string()
                    })?;
                    Ok(Json(PaperOut::Diagnostics(core::structure::diagnostics(
                        &self.cx,
                        root_id,
                        Utf8UnixPath::new(main_rel),
                        p.max.unwrap_or(100),
                    )?)))
                }
                PaperAction::Prechecks => {
                    for (name, set) in [
                        ("job_id", p.job_id.is_some()),
                        ("networked", p.networked.is_some()),
                        ("tail_lines", p.tail_lines.is_some()),
                        ("wait_ms", p.wait_ms.is_some()),
                        ("max", p.max.is_some()),
                    ] {
                        if set {
                            return Err(format!(
                                "prechecks takes only `root_id` and `main_rel`; remove `{name}`"
                            ));
                        }
                    }
                    let root_id = p.root_id.as_deref().ok_or_else(|| {
                        "prechecks requires `root_id`: the granted project to check".to_string()
                    })?;
                    let main_rel = p.main_rel.as_deref().ok_or_else(|| {
                        "prechecks requires `main_rel`: the main file to check".to_string()
                    })?;
                    Ok(Json(PaperOut::Prechecks(
                        core::structure::precompile_checks(&self.cx, root_id, Utf8UnixPath::new(main_rel))?,
                    )))
                }
                PaperAction::Readiness => {
                    for (name, set) in [
                        ("job_id", p.job_id.is_some()),
                        ("main_rel", p.main_rel.is_some()),
                        ("networked", p.networked.is_some()),
                        ("tail_lines", p.tail_lines.is_some()),
                        ("wait_ms", p.wait_ms.is_some()),
                        ("max", p.max.is_some()),
                    ] {
                        if set {
                            return Err(format!(
                                "readiness takes only `root_id`; remove `{name}`"
                            ));
                        }
                    }
                    let root_id = p.root_id.as_deref().ok_or_else(|| {
                        "readiness requires `root_id`: the granted project to assess".to_string()
                    })?;
                    Ok(Json(PaperOut::Readiness(core::compile::offline_readiness(
                        &self.cx, root_id,
                    )?)))
                }
                PaperAction::Output => {
                    for (name, set) in [
                        ("job_id", p.job_id.is_some()),
                        ("networked", p.networked.is_some()),
                        ("tail_lines", p.tail_lines.is_some()),
                        ("wait_ms", p.wait_ms.is_some()),
                        ("max", p.max.is_some()),
                    ] {
                        if set {
                            return Err(format!(
                                "output takes only `root_id` and `main_rel`; remove `{name}`"
                            ));
                        }
                    }
                    let root_id = p.root_id.as_deref().ok_or_else(|| {
                        "output requires `root_id`: the granted project to read".to_string()
                    })?;
                    let main_rel = p.main_rel.as_deref().ok_or_else(|| {
                        "output requires `main_rel`: the main file whose compiled pdf to stamp"
                            .to_string()
                    })?;
                    Ok(Json(PaperOut::Stamped(OutputStampOut {
                        stamp: core::output_stamp(&self.cx, root_id, Utf8UnixPath::new(main_rel))?,
                    })))
                }
                PaperAction::Log => {
                    for (name, set) in [
                        ("job_id", p.job_id.is_some()),
                        ("networked", p.networked.is_some()),
                        ("tail_lines", p.tail_lines.is_some()),
                        ("wait_ms", p.wait_ms.is_some()),
                    ] {
                        if set {
                            return Err(format!(
                                "log takes only `root_id`, `main_rel` and `max`; remove `{name}`"
                            ));
                        }
                    }
                    let root_id = p.root_id.as_deref().ok_or_else(|| {
                        "log requires `root_id`: the granted project whose log to read".to_string()
                    })?;
                    let main_rel = p.main_rel.as_deref().ok_or_else(|| {
                        "log requires `main_rel`: the main file whose engine log to tail"
                            .to_string()
                    })?;
                    Ok(Json(PaperOut::Logged(TextOut {
                        text: core::log_tail(&self.cx, root_id, Utf8UnixPath::new(main_rel), p.max.unwrap_or(50))?,
                    })))
                }
            }
        })
        .await
    }

    #[tool(
        description = "Read export state without writing anything: `stamp` reports main_rel's compiled-pdf stamp (mtimeMs, bytes; null before any compile), `status` reports whether a previous compile left a pdf for main_rel, `cancel` stops a running bundle export's conversion. Needs main_rel except for cancel, which takes nothing else.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    pub(crate) fn export_read(
        &self,
        Parameters(p): Parameters<ExportReadParams>,
    ) -> Result<Json<ExportReadOut>, String> {
        self.tool("export_read", || match p.action {
            ExportReadAction::Stamp => {
                let main_rel = p.main_rel.as_deref().ok_or_else(|| {
                    "stamp requires `main_rel`: the main file whose compiled pdf to stamp"
                        .to_string()
                })?;
                Ok(Json(ExportReadOut::Stamp(OutputStampOut {
                    stamp: core::output_stamp(&self.cx, &p.root_id, Utf8UnixPath::new(main_rel))?,
                })))
            }
            ExportReadAction::Status => {
                let main_rel = p.main_rel.as_deref().ok_or_else(|| {
                    "status requires `main_rel`: the main file whose compiled pdf to look for"
                        .to_string()
                })?;
                Ok(Json(ExportReadOut::Status(ExportStatusOut {
                    fresh: core::outputs_fresh(&self.cx, &p.root_id, Utf8UnixPath::new(main_rel))?,
                })))
            }
            ExportReadAction::Cancel => {
                if p.main_rel.is_some() {
                    return Err(
                        "cancel takes no `main_rel`: it stops the running bundle export's conversion"
                            .to_string(),
                    );
                }
                Ok(Json(ExportReadOut::Cancelled(CancelOut {
                    status: core::reflow::convert::cancel(&self.cx)?,
                })))
            }
        })
    }

    #[tool(
        description = "Start from a bundled or user template: the way to create a project. `list` shows every template with its main file; `create` builds parent_dir/name from one (refused when that folder exists and is not empty) and returns the new root and main file. Grant the returned root to work in it. `add_interactive_package` writes the bundled maleficium-interactive.sty beside main_rel in a granted project, the fix when prechecks or a compile report it missing; refused when a file of that name is already there.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    pub(crate) fn scaffold(
        &self,
        Parameters(p): Parameters<ScaffoldParams>,
    ) -> Result<Json<ScaffoldOut>, String> {
        self.tool("scaffold", || match p.action {
            ScaffoldAction::List => {
                for (name, set) in [
                    ("template", p.template.is_some()),
                    ("parent_dir", p.parent_dir.is_some()),
                    ("name", p.name.is_some()),
                    ("root_id", p.root_id.is_some()),
                    ("main_rel", p.main_rel.is_some()),
                ] {
                    if set {
                        return Err(format!(
                            "list takes no `{name}` (pass it under action `create`)"
                        ));
                    }
                }
                Ok(Json(ScaffoldOut::List(core::templates::list())))
            }
            ScaffoldAction::Create => {
                for (name, set) in [
                    ("root_id", p.root_id.is_some()),
                    ("main_rel", p.main_rel.is_some()),
                ] {
                    if set {
                        return Err(format!(
                            "create takes no `{name}` (pass it under action `add_interactive_package`)"
                        ));
                    }
                }
                let template = p.template.as_deref().ok_or_else(|| {
                    "create requires `template`: a template id from `list` (or \"welcome\")"
                        .to_string()
                })?;
                let parent_dir = p.parent_dir.as_deref().ok_or_else(|| {
                    "create requires `parent_dir`: the absolute folder the new project goes in"
                        .to_string()
                })?;
                let name = p.name.as_deref().ok_or_else(|| {
                    "create requires `name`: the new project's folder name".to_string()
                })?;
                Ok(Json(ScaffoldOut::Created(core::templates::instantiate(
                    template, parent_dir, name,
                )?)))
            }
            ScaffoldAction::AddInteractivePackage => {
                for (name, set) in [
                    ("template", p.template.is_some()),
                    ("parent_dir", p.parent_dir.is_some()),
                    ("name", p.name.is_some()),
                ] {
                    if set {
                        return Err(format!(
                            "add_interactive_package takes no `{name}` (pass it under action `create`)"
                        ));
                    }
                }
                let root_id = p.root_id.as_deref().ok_or_else(|| {
                    "add_interactive_package requires `root_id`: the granted project".to_string()
                })?;
                let main_rel = p.main_rel.as_deref().ok_or_else(|| {
                    "add_interactive_package requires `main_rel`: the main file it goes beside"
                        .to_string()
                })?;
                Ok(Json(ScaffoldOut::Added(PathOut {
                    path: core::templates::add_interactive_package(&self.cx, root_id, Utf8UnixPath::new(main_rel))?,
                })))
            }
        })
    }

    #[tool(
        description = "Three views of one thing: the interactive widgets of main_rel's last compile. `list` shows every widget in document order; `status` reports the approval state of each html widget and runtime so you can ask the user about all of them at once; `check` reports whether one widget may run: first what the export would refuse about its sources and options, then the approval of its html folder or custom runtime. Read-only: only the user approves, in the app's View > Widgets.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    pub(crate) fn widget(
        &self,
        Parameters(p): Parameters<WidgetParams>,
    ) -> Result<Json<WidgetOut>, String> {
        self.tool("widget", || match p.action {
            WidgetAction::List => {
                if p.widget.is_some() {
                    return Err(
                        "list takes no `widget`: it lists every widget; `check` reads one"
                            .to_string(),
                    );
                }
                let r = core::widgets::listed(&self.cx, &p.root_id, Utf8UnixPath::new(&p.main_rel));
                let _ = core::eventlog::append(std::slice::from_ref(&core::widgets::event(
                    Utf8UnixPath::new(&p.main_rel),
                    &r,
                    maleficium_events::Actor::Agent,
                )));
                Ok(Json(WidgetOut::Listed(r?)))
            }
            WidgetAction::Status => {
                if p.widget.is_some() {
                    return Err(
                        "status takes no `widget`: it reports every widget; `check` reads one"
                            .to_string(),
                    );
                }
                let s = core::widget_approval::widgets_status(
                    &self.cx,
                    &p.root_id,
                    Utf8UnixPath::new(&p.main_rel),
                )?;
                let changed: Vec<_> = s
                    .widgets
                    .iter()
                    .chain(s.runtimes.iter())
                    .filter_map(|w| {
                        core::widget_approval::digest_changed_event(
                            &p.root_id,
                            w,
                            maleficium_events::Actor::Agent,
                        )
                    })
                    .collect();
                let _ = core::eventlog::append(&changed);
                Ok(Json(WidgetOut::Status(Box::new(s))))
            }
            WidgetAction::Check => {
                let widget = p.widget.as_deref().ok_or_else(|| {
                    "check requires `widget`: the widget id, as `list` lists it".to_string()
                })?;
                let list =
                    core::widgets::widgets(&self.cx, &p.root_id, Utf8UnixPath::new(&p.main_rel))?;
                let w = list
                    .widgets
                    .iter()
                    .find(|w| w.id == widget)
                    .ok_or_else(|| format!("{} has no widget {}", p.main_rel, widget))?;
                // What the export would refuse comes first, in its words.
                core::bundle::check_widget(
                    &self.cx,
                    &p.root_id,
                    Utf8UnixPath::new(&p.main_rel),
                    w,
                )?;
                let status = match (w.kind, &w.runtime) {
                    (core::widgets::WidgetType::Custom, Some(r)) => {
                        let users: Vec<String> = list
                            .widgets
                            .iter()
                            .filter(|u| u.runtime.as_ref() == Some(r))
                            .map(|u| u.id.clone())
                            .collect();
                        let checked =
                            core::widget_approval::check_runtime(&self.cx, &p.root_id, r, &users)?;
                        checked
                            .status
                            .ok_or_else(|| checked.snapshot.invalid.clone().unwrap_or_default())?
                    }
                    _ => {
                        let target = core::widget_approval::WidgetTarget::of(
                            Utf8UnixPath::new(&p.main_rel),
                            w,
                        )?
                        .ok_or_else(|| {
                            format!(
                                "widget {widget} runs a first-party runtime: it needs no approval"
                            )
                        })?;
                        core::widget_approval::check_widget_approval(&self.cx, &p.root_id, &target)?
                            .status
                    }
                };
                if let Some(e) = core::widget_approval::digest_changed_event(
                    &p.root_id,
                    &status,
                    maleficium_events::Actor::Agent,
                ) {
                    let _ = core::eventlog::append(std::slice::from_ref(&e));
                }
                Ok(Json(WidgetOut::Checked(Box::new(WidgetCheckOut {
                    status,
                }))))
            }
        })
    }

    #[tool(
        description = "The non-destructive half of custom widget runtime authoring: drafts live in the user library, never in a project. `scaffold` starts a draft from scratch (optionally on kit modules) or extends a built-in; `validate` checks a package's manifest, entry, vendored files and static scan; `render` draws it on its own samples to a PNG you can see, headless and offline, in the library or a project's installed copy. Nothing here approves or installs: the user reviews and approves the draft in the app (View > Widgets), and only a draft that validates installs or renders.",
        output_schema = rmcp::handler::server::common::schema_for_output::<RuntimeReadOut>(),
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    pub(crate) fn runtime_read(
        &self,
        Parameters(p): Parameters<RuntimeReadParams>,
    ) -> Result<rmcp::model::CallToolResult, String> {
        self.tool("runtime_read", || {
            let structured = |out: RuntimeReadOut| {
                serde_json::to_value(&out)
                    .map(rmcp::model::CallToolResult::structured)
                    .map_err(|e| e.to_string())
            };
            let render_only = [
                ("options", p.options.is_some()),
                ("size", p.size.is_some()),
                ("dark", p.dark.is_some()),
            ];
            match p.action {
                RuntimeReadAction::Scaffold => {
                    for (name, set) in [
                        ("reference", p.reference.is_some()),
                        ("root_id", p.root_id.is_some()),
                    ]
                    .into_iter()
                    .chain(render_only)
                    {
                        if set {
                            return Err(format!(
                                "scaffold takes only `name` with `extends` or `kit`; remove `{name}` (use action `validate` or `render` to check a package)"
                            ));
                        }
                    }
                    let name = p.name.as_deref().ok_or_else(|| {
                        "scaffold requires `name`: the new draft's name".to_string()
                    })?;
                    let kit: Vec<String> = p
                        .kit
                        .as_deref()
                        .unwrap_or("")
                        .split(',')
                        .map(str::trim)
                        .filter(|m| !m.is_empty())
                        .map(String::from)
                        .collect();
                    let dir = core::runtime_author::scaffold(name, p.extends.as_deref(), &kit)?;
                    let reference = dir
                        .file_name()
                        .map(|f| f.to_string_lossy().to_string())
                        .unwrap_or_default();
                    structured(RuntimeReadOut::Scaffolded(RuntimeScaffoldOut {
                        reference,
                        path: path_string(dir),
                    }))
                }
                RuntimeReadAction::Validate => {
                    for (name, set) in [
                        ("name", p.name.is_some()),
                        ("extends", p.extends.is_some()),
                        ("kit", p.kit.is_some()),
                    ]
                    .into_iter()
                    .chain(render_only)
                    {
                        if set {
                            return Err(format!(
                                "validate takes only `reference` and `root_id`; remove `{name}` (use action `scaffold` to start a draft, `render` to draw one)"
                            ));
                        }
                    }
                    let reference = p.reference.as_deref().ok_or_else(|| {
                        "validate requires `reference`: the package ref".to_string()
                    })?;
                    let v = match &p.root_id {
                        Some(root_id) => {
                            core::runtime_author::validate_project(&self.cx, root_id, reference)?
                        }
                        None => core::runtime_author::validate_library(reference)?,
                    };
                    let valid = v.valid();
                    structured(RuntimeReadOut::Validated(RuntimeValidateOut {
                        reference: v.reference,
                        path: v.path,
                        valid,
                        errors: v.errors,
                        warnings: v.warnings,
                        manifest: v
                            .manifest
                            .map(|m| serde_json::to_value(&m).unwrap_or(serde_json::Value::Null)),
                    }))
                }
                RuntimeReadAction::Render => {
                    use base64::Engine as _;
                    for (name, set) in [
                        ("name", p.name.is_some()),
                        ("extends", p.extends.is_some()),
                        ("kit", p.kit.is_some()),
                    ] {
                        if set {
                            return Err(format!(
                                "render takes `reference` with `root_id`, `options`, `size` and `dark`; remove `{name}` (use action `scaffold` to start a draft)"
                            ));
                        }
                    }
                    let reference = p.reference.as_deref().ok_or_else(|| {
                        "render requires `reference`: the package ref".to_string()
                    })?;
                    let req = self.runtime_render_request(&p, reference)?;
                    // Refused here when it would refuse there: no renderer
                    // starts for a draft that does not validate or bind.
                    core::widgets::poster::prepare_runtime(&req)?;
                    let renderer = core::widgets::poster::cache::ProcessRenderer::find()
                        .ok_or("no Maleficium app beside this server to render with")?;
                    let r = renderer.render_runtime(&req)?;
                    let png = std::fs::read(&r.path)
                        .map_err(|e| format!("cannot read the render back: {e}"))?;
                    let mut result = structured(RuntimeReadOut::Rendered(RuntimeRenderOut {
                        reference: reference.to_string(),
                        path: r.path,
                        width: r.width,
                        height: r.height,
                        dark: req.dark,
                    }))?;
                    let data = base64::engine::general_purpose::STANDARD.encode(png);
                    result
                        .content
                        .insert(0, rmcp::model::ContentBlock::image(data, "image/png"));
                    Ok(result)
                }
            }
        })
    }

    #[tool(
        description = "See the user's open Maleficium windows, or ask one to open a project: the read-only way to meet them where they are. `windows` lists every window with its project, files and root_id, most recently active first. `request_open` shows the user a prompt naming a project folder; nothing opens until they click Open.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    pub(crate) fn presence(
        &self,
        Parameters(p): Parameters<PresenceParams>,
    ) -> Result<Json<PresenceOut>, String> {
        self.tool("presence", || match p.action {
            PresenceAction::Windows => {
                for (name, set) in [
                    ("project", p.project.is_some()),
                    ("file", p.file.is_some()),
                    ("pid", p.pid.is_some()),
                    ("wait_ms", p.wait_ms.is_some()),
                ] {
                    if set {
                        return Err(format!(
                            "windows takes no `{name}` (pass it under action `request_open`)"
                        ));
                    }
                }
                let requests = core::presence::requests();
                let windows: Vec<AppWindow> = core::presence::list()
                    .into_iter()
                    .map(|p| AppWindow {
                        request: requests
                            .iter()
                            .find(|r| r.pid == p.pid)
                            .and_then(|r| serde_json::to_value(r).ok()),
                        root_id: p
                            .project
                            .as_deref()
                            .and_then(|d| core::presence::granted_as(&self.cx, d)),
                        pid: p.pid,
                        project: p.project,
                        main_rel: p.main_rel,
                        active_rel: p.active_rel,
                        updated_ms: p.updated_ms,
                    })
                    .collect();
                let with_project = windows.iter().filter(|w| w.project.is_some()).count();
                let hint = match (windows.len(), with_project) {
                    (0, _) => "No Maleficium window is open. Ask the user to open the app and their project, or grant a folder they name.".to_string(),
                    (_, 0) => "Maleficium is open but holds no project folder. Ask the user which folder to work in, or to open it in the app.".to_string(),
                    (_, 1) => "Grant the open project's folder (session with action grant and root = project) unless it has a root_id already; work there so the user sees your edits and compiles.".to_string(),
                    _ => "Several projects are open: ask the user which one to work in before granting it; the first is the most recently active.".to_string(),
                };
                Ok(Json(PresenceOut::Windows(AppWindowsOut { windows, hint })))
            }
            PresenceAction::RequestOpen => {
                let project = p.project.as_deref().ok_or_else(|| {
                    "request_open requires `project`: the absolute folder to ask the window to open"
                        .to_string()
                })?;
                let pid = match p.pid {
                    Some(pid) => Some(narrow_u32(pid, "pid")?),
                    None => None,
                };
                let r = core::presence::request_open(pid, project, p.file.as_deref())?;
                let wait = std::time::Duration::from_millis(p.wait_ms.unwrap_or(30_000).min(120_000));
                let start = std::time::Instant::now();
                let mut now = r.clone();
                while now.outcome.is_none() && start.elapsed() < wait {
                    std::thread::sleep(std::time::Duration::from_millis(250));
                    match core::presence::request_state(r.pid, &r.id) {
                        Some(s) => now = s,
                        None => break,
                    }
                }
                let (outcome, hint) = match now.outcome {
                    Some(core::presence::OpenOutcome::Opened) => (
                        "opened",
                        match core::presence::granted_as(&self.cx, &now.project) {
                            Some(id) => format!("The user opened it. Work in it as root_id {id}; they see your edits and compiles."),
                            None => "The user opened it. Grant the folder (session with action grant and root = project) to work in it; they see your edits and compiles.".to_string(),
                        },
                    ),
                    Some(core::presence::OpenOutcome::Dismissed) => (
                        "dismissed",
                        "The user dismissed it. Do not ask again unless they say so.".to_string(),
                    ),
                    None => (
                        "waiting",
                        "The user has not answered: the prompt stays in their window. Tell them it is there; presence with action windows shows their answer later. Do not send it again.".to_string(),
                    ),
                };
                Ok(Json(PresenceOut::Asked(AppRequestOpenOut {
                    request_id: r.id,
                    pid: r.pid,
                    project: r.project,
                    file: r.file.map(|f| f.into_string()),
                    outcome: outcome.to_string(),
                    hint,
                })))
            }
        })
    }

    #[tool(
        description = "Look up one tool cluster's contract: its JSON schema, hints, examples and token-flow notes. Pass cluster (a tool name); add action for one action's calling rules. Read-only; start here instead of guessing a grouped tool's fields.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    pub(crate) fn describe(
        &self,
        Parameters(p): Parameters<DescribeParams>,
    ) -> Result<Json<DescribeOut>, String> {
        self.tool("describe", || {
            let tools = Maleficium::tool_router().list_all();
            let names: Vec<&str> = tools.iter().map(|t| t.name.as_ref()).collect();
            let t = tools.iter().find(|t| t.name == p.cluster).ok_or_else(|| {
                let mut msg = format!(
                    "unknown cluster `{}`; valid clusters: [{}]",
                    p.cluster,
                    names.join(", ")
                );
                if let Some(s) = did_you_mean(&p.cluster, &names) {
                    msg.push_str(&format!("; did you mean `{s}`?"));
                }
                msg
            })?;
            if let Some(action) = p.action.as_deref() {
                let valid = cluster_actions(&p.cluster).ok_or_else(|| {
                    format!(
                        "cluster `{}` takes no action; call describe with cluster alone",
                        p.cluster
                    )
                })?;
                if !valid.contains(&action) {
                    let mut msg = format!(
                        "unknown action `{action}` for cluster `{}`; valid actions: [{}]",
                        p.cluster,
                        valid.join(", ")
                    );
                    if let Some(s) = did_you_mean(action, valid) {
                        msg.push_str(&format!("; did you mean `{s}`?"));
                    }
                    return Err(msg);
                }
            }
            let (mut hints, mut examples, token_flow) = cluster_notes(&p.cluster);
            if let Some((hint, example)) = p
                .action
                .as_deref()
                .and_then(|action| action_notes(&p.cluster, action))
            {
                hints.insert(0, hint.to_string());
                if !examples.contains(&example) {
                    examples.insert(0, example);
                }
            }
            let docs = cluster_docs(&p.cluster).map(|(hint, docs)| {
                hints.push(hint);
                docs
            });
            Ok(Json(DescribeOut {
                docs,
                cluster: p.cluster,
                action: p.action,
                description: t.description.as_deref().unwrap_or("").to_string(),
                input_schema: serde_json::to_value(&*t.input_schema)
                    .unwrap_or(serde_json::Value::Null),
                hints,
                examples,
                token_flow,
            }))
        })
    }

    #[tool(
        description = "Install a custom widget runtime from the user library into a project: copies maleficium-runtimes/<ref>/ to the project's runtimes/<ref>/, which \\interactiveruntime[runtime=<ref>] uses. Only a draft that validates installs (run runtime_validate first). A different copy already in the project is kept unless replace is true; the same files report unchanged. Installing never approves. When the result has ask_user true, ask the user to approve the runtime in the app (View > Widgets) as its hint says: auto-approval covers only an update to a runtime the user already allowed, never a first install.",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    pub(crate) fn runtime_install(
        &self,
        Parameters(p): Parameters<RuntimeInstallParams>,
    ) -> Result<Json<RuntimeInstallOut>, String> {
        self.tool("runtime_install", || {
            let done = core::runtime_author::install(
                &self.cx,
                &p.root_id,
                &p.reference,
                p.replace.unwrap_or(false),
            )?;
            let status =
                core::widget_approval::check_runtime(&self.cx, &p.root_id, &p.reference, &[])?
                    .status
                    .ok_or_else(|| {
                        format!("{} installed but does not read as a runtime", p.reference)
                    })?;
            let next = core::runtime_author::after_install(&p.reference, &status);
            Ok(Json(RuntimeInstallOut {
                reference: done.reference,
                path: done.rel,
                files: done.files,
                outcome: done.outcome.as_str().to_string(),
                approved: next.approved,
                auto_approve: next.auto_approve,
                ask_user: next.ask_user,
                hint: next.hint,
            }))
        })
    }

    #[tool(
        description = "Write an export outside the project, never into it: `pdf` copies main_rel's compiled pdf to dest, `zip` packs the sources to dest, `bundle` writes a paper bundle at dest, `preview` writes the single-file bundle to a scratch folder and returns its path without opening anything, `open` previews then opens that path in the OS browser. Every dest is absolute and outside the project; re-exporting over an earlier bundle replaces it, a foreign folder is refused.",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    pub(crate) fn export_write(
        &self,
        Parameters(p): Parameters<ExportWriteParams>,
    ) -> Result<Json<ExportWriteOut>, String> {
        self.tool("export_write", || match p.action {
            ExportWriteAction::Pdf => {
                let main_rel = p.main_rel.as_deref().ok_or_else(|| {
                    "pdf requires `main_rel`: the main file whose compiled pdf to copy".to_string()
                })?;
                let dest = p.dest.as_deref().ok_or_else(|| {
                    "pdf requires `dest`: the absolute path outside the project to write"
                        .to_string()
                })?;
                for (name, set) in [
                    ("profile", p.profile.is_some()),
                    ("size_cap_bytes", p.size_cap_bytes.is_some()),
                ] {
                    if set {
                        return Err(format!(
                            "pdf takes only `main_rel` and `dest`; remove `{name}` (use action `bundle` for a paper bundle)"
                        ));
                    }
                }
                Ok(Json(ExportWriteOut::Exported(core::export::export_pdf(
                    &self.cx,
                    &p.root_id,
                    Utf8UnixPath::new(main_rel),
                    dest,
                )?)))
            }
            ExportWriteAction::Zip => {
                let dest = p.dest.as_deref().ok_or_else(|| {
                    "zip requires `dest`: the absolute path outside the project to write".to_string()
                })?;
                for (name, set) in [
                    ("main_rel", p.main_rel.is_some()),
                    ("profile", p.profile.is_some()),
                    ("size_cap_bytes", p.size_cap_bytes.is_some()),
                ] {
                    if set {
                        return Err(format!(
                            "zip takes only `dest`; remove `{name}` (use action `pdf` or `bundle` for a compiled output)"
                        ));
                    }
                }
                Ok(Json(ExportWriteOut::Exported(core::export::export_zip(
                    &self.cx, &p.root_id, dest,
                )?)))
            }
            ExportWriteAction::Bundle => {
                let main_rel = p.main_rel.as_deref().ok_or_else(|| {
                    "bundle requires `main_rel`: the main file whose last compile to bundle"
                        .to_string()
                })?;
                let dest = p.dest.as_deref().ok_or_else(|| {
                    "bundle requires `dest`: the absolute path outside the project to write"
                        .to_string()
                })?;
                let profile = p.profile.ok_or_else(|| {
                    "bundle requires `profile`: folder, single-file or hosted".to_string()
                })?;
                let r = core::bundle::export_bundle(
                    &self.cx,
                    &p.root_id,
                    Utf8UnixPath::new(main_rel),
                    dest,
                    profile,
                    p.size_cap_bytes,
                );
                Self::log_bundle_event(Utf8UnixPath::new(main_rel), profile, &r);
                Ok(Json(ExportWriteOut::Bundle(r?)))
            }
            ExportWriteAction::Preview => {
                let main_rel = p.main_rel.as_deref().ok_or_else(|| {
                    "preview requires `main_rel`: the main file whose last compile to preview"
                        .to_string()
                })?;
                for (name, set) in [
                    ("dest", p.dest.is_some()),
                    ("profile", p.profile.is_some()),
                    ("size_cap_bytes", p.size_cap_bytes.is_some()),
                ] {
                    if set {
                        return Err(format!(
                            "preview takes only `main_rel`; remove `{name}` (the core picks the scratch folder)"
                        ));
                    }
                }
                let r = core::bundle::preview_bundle(&self.cx, &p.root_id, Utf8UnixPath::new(main_rel));
                Self::log_bundle_event(
                    Utf8UnixPath::new(main_rel),
                    core::bundle::BundleProfile::SingleFile,
                    &r,
                );
                let r = r?;
                Ok(Json(ExportWriteOut::Preview(PreviewBundleOut {
                    hint: format!("open {} in a browser to view it", r.path),
                    path: r.path,
                    bytes: r.bytes,
                    widgets: r.widgets,
                    warnings: r.warnings,
                })))
            }
            ExportWriteAction::Open => {
                let main_rel = p.main_rel.as_deref().ok_or_else(|| {
                    "open requires `main_rel`: the main file whose last compile to show in the browser"
                        .to_string()
                })?;
                for (name, set) in [
                    ("dest", p.dest.is_some()),
                    ("profile", p.profile.is_some()),
                    ("size_cap_bytes", p.size_cap_bytes.is_some()),
                ] {
                    if set {
                        return Err(format!(
                            "open takes only `main_rel`; remove `{name}` (use action `preview` to only get the path)"
                        ));
                    }
                }
                let r = core::bundle::preview_bundle(&self.cx, &p.root_id, Utf8UnixPath::new(main_rel));
                Self::log_bundle_event(
                    Utf8UnixPath::new(main_rel),
                    core::bundle::BundleProfile::SingleFile,
                    &r,
                );
                let r = r?;
                open::that_detached(&r.path)
                    .map_err(|e| format!("cannot open {} in the browser: {e}", r.path))?;
                Ok(Json(ExportWriteOut::Bundle(r)))
            }
        })
    }

    #[tool(
        description = "Look at the compiled PDF through SyncTeX or a rendered region: how the output shows a source position. `forward` maps a source line (tex_rel with line) to its PDF page; `inverse` maps a PDF position (page with x and y) to its source line; `snippet` returns the page and region where a source line, label or page landed, with its source lines (and a PNG when with_image is true). Needs a compiled main_rel; stale is true when sources changed after the compile.",
        output_schema = rmcp::handler::server::common::schema_for_output::<SyncViewOut>(),
        meta = ui_meta(Some(SNIPPET_VIEW_URI), &["model", "app"])
    ,
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    pub(crate) fn sync_view(
        &self,
        Parameters(p): Parameters<SyncViewParams>,
    ) -> Result<rmcp::model::CallToolResult, String> {
        self.tool("sync_view", || {
            use base64::Engine as _;
            let value = match p.action {
                SyncViewAction::Forward => {
                    let tex_rel = p.tex_rel.as_deref().ok_or_else(|| {
                        "forward requires `tex_rel`: the source file whose line to map".to_string()
                    })?;
                    let line = p.line.ok_or_else(|| {
                        "forward requires `line`: the 1-based source line to map".to_string()
                    })?;
                    p.reject(
                        &[
                            ("label", p.label.is_some()),
                            ("page", p.page.is_some()),
                            ("x", p.x.is_some()),
                            ("y", p.y.is_some()),
                            ("with_image", p.with_image.is_some()),
                        ],
                        "forward",
                    )?;
                    let hit = core::forward(
                        &self.cx,
                        &p.root_id,
                        Utf8UnixPath::new(&p.main_rel),
                        tex_rel,
                        narrow_u32(line, "line")?,
                    )?;
                    serde_json::to_value(&hit).map_err(|e| e.to_string())?
                }
                SyncViewAction::Inverse => {
                    let page = p.page.ok_or_else(|| {
                        "inverse requires `page`: the 1-based PDF page to map back".to_string()
                    })?;
                    p.reject(
                        &[
                            ("tex_rel", p.tex_rel.is_some()),
                            ("line", p.line.is_some()),
                            ("label", p.label.is_some()),
                            ("with_image", p.with_image.is_some()),
                        ],
                        "inverse",
                    )?;
                    let hit = core::inverse(
                        &self.cx,
                        &p.root_id,
                        Utf8UnixPath::new(&p.main_rel),
                        narrow_u32(page, "page")?,
                        p.x.unwrap_or(0.0),
                        p.y.unwrap_or(0.0),
                    )?;
                    serde_json::to_value(&hit).map_err(|e| e.to_string())?
                }
                SyncViewAction::Snippet => {
                    p.reject(&[("x", p.x.is_some()), ("y", p.y.is_some())], "snippet")?;
                    let target = p.target()?;
                    let s = core::snippet::snippet(
                        &self.cx,
                        &p.root_id,
                        Utf8UnixPath::new(&p.main_rel),
                        &target,
                        p.with_image.unwrap_or(false),
                    )?;
                    let value = serde_json::to_value(&s).map_err(|e| e.to_string())?;
                    if let Some(png) = &s.png {
                        let data = base64::engine::general_purpose::STANDARD.encode(png);
                        let mut result = rmcp::model::CallToolResult::structured(value);
                        result
                            .content
                            .insert(0, rmcp::model::ContentBlock::image(data, "image/png"));
                        return Ok(result);
                    }
                    value
                }
            };
            Ok(rmcp::model::CallToolResult::structured(value))
        })
    }

    #[tool(
        description = "Re-render a page of main_rel's compiled PDF, or a band of it, as a PNG at another scale: the View's own refresh. `render` returns the PNG for page (or its region band); scale defaults to 2 and clamps to 0.5..3. App-only: the model reads page images through sync_view's snippet instead.",
        output_schema = rmcp::handler::server::common::schema_for_output::<SyncRenderOut>(),
        meta = ui_meta(Some(SNIPPET_VIEW_URI), &["app"])
    ,
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    pub(crate) fn sync_render(
        &self,
        Parameters(p): Parameters<SyncRenderParams>,
    ) -> Result<rmcp::model::CallToolResult, String> {
        self.tool("sync_render", || match p.action {
            SyncRenderAction::Render => {
                use base64::Engine as _;
                let r = core::snippet::render_page(
                    &self.cx,
                    &p.root_id,
                    Utf8UnixPath::new(&p.main_rel),
                    narrow_u32(p.page, "page")?,
                    p.region,
                    p.scale,
                )?;
                let value = serde_json::to_value(&r).map_err(|e| e.to_string())?;
                let mut result = rmcp::model::CallToolResult::structured(value);
                let data = base64::engine::general_purpose::STANDARD.encode(&r.png);
                result
                    .content
                    .insert(0, rmcp::model::ContentBlock::image(data, "image/png"));
                Ok(result)
            }
        })
    }

    #[tool(
        description = "Delete a project file to the app-local trash, or restore one: the only way to remove project files. `delete` needs no confirm on the first call: without confirm it is refused with the file's absolute path; call again with that path as confirm to delete. `undo` restores a trashed file by its trash_path.",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    pub(crate) fn file_mutate(
        &self,
        Parameters(p): Parameters<FileMutateParams>,
    ) -> Result<Json<FileMutateOut>, String> {
        self.tool("file_mutate", || match p.action {
            FileMutateAction::Delete => {
                let rel = p.rel.as_deref().ok_or_else(|| {
                    "delete requires `rel`: the project-relative file to trash".to_string()
                })?;
                if p.trash_path.is_some() {
                    return Err(
                        "delete takes no `trash_path`: it trashes by `rel`, and `undo` restores by `trash_path`"
                            .to_string(),
                    );
                }
                let confirm = p.confirm.as_deref().unwrap_or("");
                let trash_path = core::trash_file(&self.cx, &p.root_id, rel, confirm)?;
                Ok(Json(FileMutateOut::Deleted(DeleteOut { trash_path })))
            }
            FileMutateAction::Undo => {
                let trash_path = p.trash_path.as_deref().ok_or_else(|| {
                    "undo requires `trash_path`: the trash path from a `delete`".to_string()
                })?;
                for (name, set) in [
                    ("rel", p.rel.is_some()),
                    ("confirm", p.confirm.is_some()),
                ] {
                    if set {
                        return Err(format!(
                            "undo takes only `trash_path`; remove `{name}` (delete trashes by `rel`, undo restores by `trash_path`)"
                        ));
                    }
                }
                let path = core::undo_trash(&self.cx, &p.root_id, trash_path)?;
                Ok(Json(FileMutateOut::Restored(PathOut { path })))
            }
        })
    }

    #[tool(
        description = "Map a document's structure without compiling: the read-only way to learn what a project holds. `outline` sections of one file; `file_graph`, `labels_refs` and `citations` the inputs, labels and cites reachable from main_rel; `document_structure` the conversion's sections, theorems and figures; `definition` where a label, cite key, macro or input is defined. Reads saved files on disk, never the editor buffers.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    pub(crate) fn structure(
        &self,
        Parameters(p): Parameters<StructureParams>,
    ) -> Result<Json<StructureOut>, String> {
        self.tool("structure", || match p.action {
            StructureAction::Outline => {
                let rel = p.rel.as_deref().ok_or_else(|| {
                    "outline requires `rel`: the project-relative file to outline".to_string()
                })?;
                for (name, set) in [
                    ("main_rel", p.main_rel.is_some()),
                    ("kind", p.kind.is_some()),
                    ("key", p.key.is_some()),
                    ("line", p.line.is_some()),
                    ("col", p.col.is_some()),
                ] {
                    if set {
                        return Err(format!(
                            "outline takes only `rel`; remove `{name}` (use action `definition` to look a key up)"
                        ));
                    }
                }
                Ok(Json(StructureOut::Outline(
                    core::structure::outline_of(&self.cx, &p.root_id, rel)?,
                )))
            }
            StructureAction::FileGraph => {
                let main_rel = p.main_rel.as_deref().ok_or_else(|| {
                    "file_graph requires `main_rel`: the main file whose inputs to walk"
                        .to_string()
                })?;
                for (name, set) in [
                    ("rel", p.rel.is_some()),
                    ("kind", p.kind.is_some()),
                    ("key", p.key.is_some()),
                    ("line", p.line.is_some()),
                    ("col", p.col.is_some()),
                ] {
                    if set {
                        return Err(format!(
                            "file_graph takes only `main_rel`; remove `{name}`"
                        ));
                    }
                }
                Ok(Json(StructureOut::FileGraph(core::structure::file_graph(
                    &self.cx,
                    &p.root_id,
                    Utf8UnixPath::new(main_rel),
                )?)))
            }
            StructureAction::LabelsRefs => {
                let main_rel = p.main_rel.as_deref().ok_or_else(|| {
                    "labels_refs requires `main_rel`: the main file whose labels to list"
                        .to_string()
                })?;
                for (name, set) in [
                    ("rel", p.rel.is_some()),
                    ("kind", p.kind.is_some()),
                    ("key", p.key.is_some()),
                    ("line", p.line.is_some()),
                    ("col", p.col.is_some()),
                ] {
                    if set {
                        return Err(format!(
                            "labels_refs takes only `main_rel`; remove `{name}`"
                        ));
                    }
                }
                Ok(Json(StructureOut::LabelsRefs(core::structure::labels_refs(
                    &self.cx,
                    &p.root_id,
                    Utf8UnixPath::new(main_rel),
                )?)))
            }
            StructureAction::Citations => {
                let main_rel = p.main_rel.as_deref().ok_or_else(|| {
                    "citations requires `main_rel`: the main file whose cites to check"
                        .to_string()
                })?;
                for (name, set) in [
                    ("rel", p.rel.is_some()),
                    ("kind", p.kind.is_some()),
                    ("key", p.key.is_some()),
                    ("line", p.line.is_some()),
                    ("col", p.col.is_some()),
                ] {
                    if set {
                        return Err(format!(
                            "citations takes only `main_rel`; remove `{name}`"
                        ));
                    }
                }
                Ok(Json(StructureOut::Citations(core::structure::citations(
                    &self.cx,
                    &p.root_id,
                    Utf8UnixPath::new(main_rel),
                )?)))
            }
            StructureAction::DocumentStructure => {
                let main_rel = p.main_rel.as_deref().ok_or_else(|| {
                    "document_structure requires `main_rel`: the main file to convert"
                        .to_string()
                })?;
                for (name, set) in [
                    ("rel", p.rel.is_some()),
                    ("kind", p.kind.is_some()),
                    ("key", p.key.is_some()),
                    ("line", p.line.is_some()),
                    ("col", p.col.is_some()),
                ] {
                    if set {
                        return Err(format!(
                            "document_structure takes only `main_rel`; remove `{name}`"
                        ));
                    }
                }
                Ok(Json(StructureOut::Document(
                    core::document::document_structure(&self.cx, &p.root_id, Utf8UnixPath::new(main_rel))?,
                )))
            }
            StructureAction::Definition => {
                use core::search::DefinitionTarget;
                let by_key = p.kind.is_some() || p.key.is_some();
                let at_position = p.rel.is_some() || p.line.is_some() || p.col.is_some();
                if by_key && at_position {
                    return Err(
                        "definition takes kind and key, or rel, line and col: not both"
                            .to_string(),
                    );
                }
                let target = match (p.kind, p.key, p.rel, p.line, p.col) {
                    (Some(kind), Some(key), _, _, _) => {
                        let command = (kind == maleficium_index::definition::RefKind::Input)
                            .then(|| "input".to_string());
                        DefinitionTarget::Ref(maleficium_index::definition::RefAt {
                            kind,
                            key,
                            command,
                        })
                    }
                    (_, _, Some(rel), Some(line), Some(col)) => DefinitionTarget::At {
                        rel,
                        line: narrow_u32(line, "line")?,
                        col: narrow_u32(col, "col")?,
                    },
                    _ => return Err("pass kind and key, or rel, line and col".to_string()),
                };
                Ok(Json(StructureOut::Definition(DefinitionOut {
                    lookup: core::search::definition(
                        &self.cx,
                        &p.root_id,
                        target,
                        p.main_rel.as_deref(),
                    )?,
                })))
            }
        })
    }

    #[tool(
        description = "Search project text or find files by name: `search` hunts a label, reference or string across saved files, `find_files` locates a file by fuzzy name. Hits reachable from `main_rel` rank first for `search`. Cap results with `max`.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    pub(crate) fn search(
        &self,
        Parameters(p): Parameters<SearchParams>,
    ) -> Result<Json<SearchOut>, String> {
        self.tool("search", || {
            match p.action {
                SearchAction::Search => {
                    let pattern = p.pattern.ok_or_else(|| {
                        "search requires `pattern`: the label, reference or string to hunt across saved files".to_string()
                    })?;
                    if p.query.is_some() {
                        return Err(
                            "search takes no `query`; use action `find_files` to locate a file by fuzzy name"
                                .to_string(),
                        );
                    }
                    let q = maleficium_index::search::Query {
                        pattern,
                        regex: p.regex.unwrap_or(false),
                        case_sensitive: p.case_sensitive.unwrap_or(false),
                        whole_word: p.whole_word.unwrap_or(false),
                    };
                    Ok(Json(SearchOut::Hits(core::search::search(
                        &self.cx,
                        &p.root_id,
                        &q,
                        p.main_rel.as_deref(),
                        p.max.unwrap_or(core::search::MAX_HITS),
                    )?)))
                }
                SearchAction::FindFiles => {
                    let query = p.query.ok_or_else(|| {
                        "find_files requires `query`: the fuzzy file-name string".to_string()
                    })?;
                    for (name, set) in [
                        ("pattern", p.pattern.is_some()),
                        ("regex", p.regex.is_some()),
                        ("case_sensitive", p.case_sensitive.is_some()),
                        ("whole_word", p.whole_word.is_some()),
                        ("main_rel", p.main_rel.is_some()),
                    ] {
                        if set {
                            return Err(format!(
                                "find_files takes only query + max; remove `{name}` (use action `search` for text search)"
                            ));
                        }
                    }
                    Ok(Json(SearchOut::Files(FindFilesOut {
                        files: core::search::find_files(
                            &self.cx,
                            &p.root_id,
                            &query,
                            p.max.unwrap_or(core::search::MAX_FILE_MATCHES),
                        )?,
                    })))
                }
            }
        })
    }

    #[tool(
        description = "Preview, apply or undo a project-wide replace: `preview` dry-runs across saved files and returns per-file revisions plus a token, `apply` writes by token and is refused whole if any file changed since the preview, `undo` restores a batch. Always preview before apply; keep the batch to undo.",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    pub(crate) fn replace(
        &self,
        Parameters(p): Parameters<ReplaceParams>,
    ) -> Result<Json<ReplaceOut>, String> {
        self.tool("replace", || {
            match p.action {
                ReplaceAction::Preview => {
                    let pattern = p.pattern.ok_or_else(|| {
                        "preview requires `pattern`: the same text or regex `search` would hunt"
                            .to_string()
                    })?;
                    let replacement = p.replacement.ok_or_else(|| {
                        "preview requires `replacement`: the text to write (`$1` / `${name}` expand under regex=true)".to_string()
                    })?;
                    for (name, set) in [
                        ("token", p.token.is_some()),
                        ("batch", p.batch.is_some()),
                    ] {
                        if set {
                            return Err(format!(
                                "preview takes no `{name}`; it dry-runs and returns a token for `apply`"
                            ));
                        }
                    }
                    let q = maleficium_index::search::Query {
                        pattern,
                        regex: p.regex.unwrap_or(false),
                        case_sensitive: p.case_sensitive.unwrap_or(false),
                        whole_word: p.whole_word.unwrap_or(false),
                    };
                    Ok(Json(ReplaceOut::Preview(core::replace::preview(
                        &self.cx,
                        &p.root_id,
                        &q,
                        &replacement,
                        p.main_rel.as_deref(),
                    )?)))
                }
                ReplaceAction::Apply => {
                    let token = p.token.ok_or_else(|| {
                        "apply requires `token`: the token from `preview`".to_string()
                    })?;
                    for (name, set) in [
                        ("pattern", p.pattern.is_some()),
                        ("replacement", p.replacement.is_some()),
                        ("regex", p.regex.is_some()),
                        ("case_sensitive", p.case_sensitive.is_some()),
                        ("whole_word", p.whole_word.is_some()),
                        ("main_rel", p.main_rel.is_some()),
                        ("batch", p.batch.is_some()),
                    ] {
                        if set {
                            return Err(format!(
                                "apply takes only `token`; remove `{name}` (preview again to change the plan)"
                            ));
                        }
                    }
                    Ok(Json(ReplaceOut::Applied(core::replace::apply(
                        &self.cx,
                        &p.root_id,
                        &token,
                        &[],
                    )?)))
                }
                ReplaceAction::Undo => {
                    let batch = p.batch.ok_or_else(|| {
                        "undo requires `batch`: the batch id from `apply`".to_string()
                    })?;
                    for (name, set) in [
                        ("pattern", p.pattern.is_some()),
                        ("replacement", p.replacement.is_some()),
                        ("regex", p.regex.is_some()),
                        ("case_sensitive", p.case_sensitive.is_some()),
                        ("whole_word", p.whole_word.is_some()),
                        ("main_rel", p.main_rel.is_some()),
                        ("token", p.token.is_some()),
                    ] {
                        if set {
                            return Err(format!(
                                "undo takes only `batch`; remove `{name}`"
                            ));
                        }
                    }
                    Ok(Json(ReplaceOut::Undone(ReplaceUndoOut {
                        restored: core::replace::undo(&self.cx, &p.root_id, &batch)?,
                    })))
                }
            }
        })
    }
}
