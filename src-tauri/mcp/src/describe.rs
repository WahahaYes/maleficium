//! The `describe` tool's documentation: per-cluster docs, actions, notes and
//! worked examples.

use maleficium_core as core;

/// The runtime contract, the kit's module API and the paper side, as
/// authors read them.
pub(crate) const RUNTIMES_DOCS: &str = include_str!("../../../docs/RUNTIMES.md");
pub(crate) const KIT_DOCS: &str = include_str!("../../../docs/KIT.md");
pub(crate) const PAPERS_DOCS: &str = include_str!("../../../docs/INTERACTIVE-PAPERS.md");

/// The worked examples RUNTIMES.md names, as `(package path, source)`:
/// series@1 (a param drawn with kit controls) and chart-tip@1 (extends).
pub(crate) const WORKED_EXAMPLES: &[(&str, &str)] = &[
    (
        "series@1/runtime.json",
        include_str!("../../../embed-runtime/samples/series@1/runtime.json"),
    ),
    (
        "series@1/index.html",
        include_str!("../../../embed-runtime/samples/series@1/index.html"),
    ),
    (
        "series@1/samples/data.csv",
        include_str!("../../../embed-runtime/samples/series@1/samples/data.csv"),
    ),
    (
        "chart-tip@1/runtime.json",
        include_str!("../../../embed-runtime/samples/chart-tip@1/runtime.json"),
    ),
    (
        "chart-tip@1/tooltip.js",
        include_str!("../../../embed-runtime/samples/chart-tip@1/tooltip.js"),
    ),
];

/// The worked examples as a markdown appendix, one fenced block per file.
pub(crate) fn worked_examples() -> String {
    let mut out = String::from(
        "# Worked examples\n\nThe sources of the samples RUNTIMES.md names (embed-runtime/samples/), to start from. Their LICENSE files are MIT-0.\n",
    );
    for (path, text) in WORKED_EXAMPLES {
        let lang = match path.rsplit('.').next() {
            Some("json") => "json",
            Some("html") => "html",
            Some("js") => "js",
            _ => "",
        };
        out.push_str(&format!(
            "\n## {path}\n\n```{lang}\n{}\n```\n",
            text.trim_end()
        ));
    }
    out
}

/// A cluster's reference documents and the hint that says what they hold.
pub(crate) fn cluster_docs(cluster: &str) -> Option<(String, String)> {
    match cluster {
        "runtime_read" => Some((
            format!(
                "docs carries RUNTIMES.md (the package, runtime.json, the bridge, params, selections, layout, tokens, scan rules, extends), KIT.md (the kit modules {}@{}: {}), then the worked examples' sources (series@1: a param with kit controls; chart-tip@1: extends). The paper side (\\interactiveruntime, \\maleficiumparam, bind=) is describe widget's docs, INTERACTIVE-PAPERS.md.",
                core::runtimes::KIT_NAME,
                core::runtimes::KIT_MAJOR,
                core::runtimes::KIT_MODULES.join(", ")
            ),
            format!(
                "{RUNTIMES_DOCS}\n---\n\n{KIT_DOCS}\n---\n\n{}",
                worked_examples()
            ),
        )),
        "widget" => Some((
            "docs carries INTERACTIVE-PAPERS.md: the widget macros, document params and bind=, linked selections, posters, approval and export. Writing a runtime is describe runtime_read's docs, RUNTIMES.md and KIT.md.".to_string(),
            PAPERS_DOCS.to_string(),
        )),
        _ => None,
    }
}

/// The valid actions of every grouped tool, in wire spelling. `describe`
/// validates its `action` against this list; the per-action tests pin each
/// entry to its tool.
pub(crate) fn cluster_actions(cluster: &str) -> Option<&'static [&'static str]> {
    match cluster {
        "session" => Some(&["grant", "info"]),
        "file" => Some(&["read", "list"]),
        "file_mutate" => Some(&["delete", "undo"]),
        "structure" => Some(&[
            "outline",
            "file_graph",
            "labels_refs",
            "citations",
            "document_structure",
            "definition",
        ]),
        "sync_view" => Some(&["forward", "inverse", "snippet"]),
        "sync_render" => Some(&["render"]),
        "scaffold" => Some(&["list", "create", "add_interactive_package"]),
        "presence" => Some(&["windows", "request_open"]),
        "search" => Some(&["search", "find_files"]),
        "replace" => Some(&["preview", "apply", "undo"]),
        "export_read" => Some(&["stamp", "status", "cancel"]),
        "export_write" => Some(&["pdf", "zip", "bundle", "preview", "open"]),
        "widget" => Some(&["list", "status", "check"]),
        "runtime_read" => Some(&["scaffold", "validate", "render"]),
        "paper" => Some(&[
            "start",
            "poll",
            "cancel",
            "diagnostics",
            "prechecks",
            "readiness",
            "output",
            "log",
        ]),
        _ => None,
    }
}

/// One action's calling rules: the fields it needs and a minimal call.
pub(crate) fn action_notes(
    cluster: &str,
    action: &str,
) -> Option<(&'static str, serde_json::Value)> {
    use serde_json::json;
    let note = match (cluster, action) {
        ("session", "grant") => (
            "grant needs `root`: the absolute project folder. Reuse the root_id for every later call.",
            json!({"root_id": "agent", "action": "grant", "root": "/abs/proj"}),
        ),
        ("session", "info") => (
            "info takes no `root`: it shows the folder already granted as this root_id.",
            json!({"root_id": "agent", "action": "info"}),
        ),
        ("file", "read") => (
            "read needs `rel`: the project-relative file, returned as UTF-8 text.",
            json!({"root_id": "agent", "action": "read", "rel": "main.tex"}),
        ),
        ("file", "list") => (
            "list takes an optional `rel` (defaults to the root) and lists one level, depth 1.",
            json!({"root_id": "agent", "action": "list", "rel": "chapters"}),
        ),
        ("file_mutate", "delete") => (
            "delete needs `rel`. Without `confirm` it is refused with the file's absolute path; pass that back as `confirm` to delete.",
            json!({"root_id": "agent", "action": "delete", "rel": "draft-old.tex"}),
        ),
        ("file_mutate", "undo") => (
            "undo takes only `trash_path`: the trash path from a `delete`.",
            json!({"root_id": "agent", "action": "undo", "trash_path": "/tmp/trash/draft-old.tex"}),
        ),
        ("structure", "outline") => (
            "outline takes only `rel`: sections of one file with labels, figures and tables.",
            json!({"root_id": "agent", "action": "outline", "rel": "main.tex"}),
        ),
        ("structure", "file_graph") => (
            "file_graph takes only `main_rel`: every file reachable over inputs, missing ones flagged.",
            json!({"root_id": "agent", "action": "file_graph", "main_rel": "main.tex"}),
        ),
        ("structure", "labels_refs") => (
            "labels_refs takes only `main_rel`: each label with file and line, each ref-use with whether its key is defined.",
            json!({"root_id": "agent", "action": "labels_refs", "main_rel": "main.tex"}),
        ),
        ("structure", "citations") => (
            "citations takes only `main_rel`: each cite key with file, line, and whether a bib entry defines it.",
            json!({"root_id": "agent", "action": "citations", "main_rel": "main.tex"}),
        ),
        ("structure", "document_structure") => (
            "document_structure takes only `main_rel`: the conversion's sections, theorems, equations, figures and widget placeholders.",
            json!({"root_id": "agent", "action": "document_structure", "main_rel": "main.tex"}),
        ),
        ("structure", "definition") => (
            "definition takes kind with key, or rel with line and col (never both); main_rel is optional. Keys use the source spelling: macros carry their backslash.",
            json!({"root_id": "agent", "action": "definition", "kind": "label", "key": "sec:hi"}),
        ),
        ("sync_view", "forward") => (
            "forward needs `main_rel`, `tex_rel` and `line`: the PDF page showing that source line.",
            json!({"root_id": "agent", "action": "forward", "main_rel": "main.tex", "tex_rel": "chapters/method.tex", "line": 10}),
        ),
        ("sync_view", "inverse") => (
            "inverse needs `main_rel` and `page`; `x` and `y` default to 0: the source file and line at that PDF position.",
            json!({"root_id": "agent", "action": "inverse", "main_rel": "main.tex", "page": 1, "x": 100.0, "y": 600.0}),
        ),
        ("sync_view", "snippet") => (
            "snippet needs `main_rel` and exactly one target: tex_rel with line, label, or page. `with_image` adds the region as a PNG; images cost context.",
            json!({"root_id": "agent", "action": "snippet", "main_rel": "main.tex", "label": "tab:results", "with_image": true}),
        ),
        ("sync_render", "render") => (
            "render needs `main_rel` and `page`; `region` crops to a band, `scale` defaults to 2. App-only refresh for the View.",
            json!({"root_id": "agent", "action": "render", "main_rel": "main.tex", "page": 1}),
        ),
        ("scaffold", "list") => (
            "list takes nothing: the bundled set plus the user's own, each with its main file.",
            json!({"action": "list"}),
        ),
        ("scaffold", "create") => (
            "create needs `template`, `parent_dir` (absolute) and `name`. Refused when the folder exists and is not empty.",
            json!({"action": "create", "template": "article", "parent_dir": "/abs/work", "name": "paper"}),
        ),
        ("scaffold", "add_interactive_package") => (
            "add_interactive_package needs `root_id` and `main_rel`: it writes the bundled maleficium-interactive.sty beside the main file. Refused when that file is already there.",
            json!({"root_id": "agent", "action": "add_interactive_package", "main_rel": "main.tex"}),
        ),
        ("presence", "windows") => (
            "windows takes nothing: every open window with its project, files and root_id, most recently active first.",
            json!({"action": "windows"}),
        ),
        ("presence", "request_open") => (
            "request_open needs `project` (absolute); `file`, `pid` and `wait_ms` are optional. Nothing opens until the user clicks Open.",
            json!({"action": "request_open", "project": "/abs/proj", "wait_ms": 0}),
        ),
        ("search", "search") => (
            "search needs `pattern` (regex when `regex` is true); hits reachable from `main_rel` rank first. Cap with `max`.",
            json!({"root_id": "agent", "action": "search", "pattern": "figure", "main_rel": "main.tex"}),
        ),
        ("search", "find_files") => (
            "find_files takes only `query` and `max`: fuzzy file-name matches.",
            json!({"root_id": "agent", "action": "find_files", "query": "meth"}),
        ),
        ("replace", "preview") => (
            "preview needs `pattern` and `replacement` (same flags as search) and writes nothing; it returns per-file revisions plus a token.",
            json!({"root_id": "agent", "action": "preview", "pattern": "sec:method", "replacement": "sec:approach"}),
        ),
        ("replace", "apply") => (
            "apply takes only `token`: writes the previewed plan whole, or refuses it whole when a file changed. A token applies once.",
            json!({"root_id": "agent", "action": "apply", "token": "preview-token"}),
        ),
        ("replace", "undo") => (
            "undo takes only `batch`: the batch id from `apply`. Restores exact bytes.",
            json!({"root_id": "agent", "action": "undo", "batch": "batch-id"}),
        ),
        ("export_read", "stamp") => (
            "stamp needs `main_rel`: the compiled pdf's stamp, or null before any compile.",
            json!({"root_id": "agent", "action": "stamp", "main_rel": "main.tex"}),
        ),
        ("export_read", "status") => (
            "status needs `main_rel`: whether a previous compile left a pdf for it.",
            json!({"root_id": "agent", "action": "status", "main_rel": "main.tex"}),
        ),
        ("export_read", "cancel") => (
            "cancel takes nothing: it stops the running bundle export's conversion.",
            json!({"root_id": "agent", "action": "cancel"}),
        ),
        ("export_write", "pdf") => (
            "pdf needs `main_rel` and `dest` (absolute, outside the project): copies the compiled pdf.",
            json!({"root_id": "agent", "action": "pdf", "main_rel": "main.tex", "dest": "/abs/paper.pdf"}),
        ),
        ("export_write", "zip") => (
            "zip takes only `dest` (absolute, outside the project): packs the sources.",
            json!({"root_id": "agent", "action": "zip", "dest": "/abs/proj.zip"}),
        ),
        ("export_write", "bundle") => (
            "bundle needs `main_rel`, `dest` and `profile` (folder, single-file or hosted).",
            json!({"root_id": "agent", "action": "bundle", "main_rel": "main.tex", "dest": "/abs/bundle", "profile": "single-file"}),
        ),
        ("export_write", "preview") => (
            "preview takes only `main_rel`: writes the single-file bundle to a scratch folder and returns its path, opening nothing.",
            json!({"root_id": "agent", "action": "preview", "main_rel": "main.tex"}),
        ),
        ("export_write", "open") => (
            "open takes only `main_rel`: previews, then opens the path in the OS browser.",
            json!({"root_id": "agent", "action": "open", "main_rel": "main.tex"}),
        ),
        ("widget", "list") => (
            "list takes only `main_rel`: every widget of the last compile in document order, empty when the document declares none.",
            json!({"root_id": "agent", "action": "list", "main_rel": "main.tex"}),
        ),
        ("widget", "status") => (
            "status takes only `main_rel`: the approval state of each html widget and runtime, so you can ask the user about all of them at once.",
            json!({"root_id": "agent", "action": "status", "main_rel": "main.tex"}),
        ),
        ("widget", "check") => (
            "check needs `main_rel` and `widget` (the id, as list shows it): whether it may run, or approval_required as a normal result. Do not poll it: it only changes when the user acts.",
            json!({"root_id": "agent", "action": "check", "main_rel": "main.tex", "widget": "fig-demo"}),
        ),
        ("runtime_read", "scaffold") => (
            "scaffold needs `name` (the draft's name); either `extends` (a built-in: chart@1, model@1 or plotly@1) or `kit` (m-kit modules, comma-separated) is optional: it writes only to the user library, never to a project.",
            json!({"action": "scaffold", "name": "orbit-view", "kit": "scales,axes,controls"}),
        ),
        ("runtime_read", "validate") => (
            "validate needs `reference` (the package ref); with `root_id` the project's installed copy, without it the user library's. Read-only: it never approves or installs.",
            json!({"action": "validate", "reference": "orbit-view@1"}),
        ),
        ("runtime_read", "render") => (
            "render needs `reference`; `root_id`, `options` (a JSON object string), `size` (WxH) and `dark` are optional. It draws the package's own samples/ headless, unapproved and offline, and returns the PNG as an image: look, edit the draft, render again. A draft that does not validate does not render.",
            json!({"action": "render", "reference": "orbit-view@1", "options": "{\"caption\":\"Orbit\"}", "size": "480x320"}),
        ),
        ("paper", "start") => (
            "start needs `root_id`; `main_rel` is optional (without it the job compiles the same main file the app would). Returns the job id; poll it.",
            json!({"root_id": "agent", "action": "start", "main_rel": "main.tex"}),
        ),
        ("paper", "poll") => (
            "poll needs only `job_id`; `tail_lines` and `wait_ms` (up to 60000) are optional. A running job reports lines so far; poll again or wait.",
            json!({"action": "poll", "job_id": "job-1"}),
        ),
        ("paper", "cancel") => (
            "cancel takes only `job_id`: it stops the running job. A settled job reports nothing to cancel.",
            json!({"action": "cancel", "job_id": "job-1"}),
        ),
        ("paper", "diagnostics") => (
            "diagnostics needs `main_rel`: the last compile's errors and warnings, capped by `max` (default 100). Before any compile it returns compiled:false with empty diagnostics; run start then poll first.",
            json!({"root_id": "agent", "action": "diagnostics", "main_rel": "main.tex"}),
        ),
        ("paper", "prechecks") => (
            "prechecks needs only `main_rel`: the blockers before compiling (missing packages, biber, shell-escape, fonts).",
            json!({"root_id": "agent", "action": "prechecks", "main_rel": "main.tex"}),
        ),
        ("paper", "readiness") => (
            "readiness takes only `root_id`: whether the project compiles offline (ready, needs-network, needs-tool, needs-font, blocked or unverified).",
            json!({"root_id": "agent", "action": "readiness"}),
        ),
        ("paper", "output") => (
            "output needs only `main_rel`: the compiled pdf's stamp, or null before any compile; it changes whenever anyone recompiles.",
            json!({"root_id": "agent", "action": "output", "main_rel": "main.tex"}),
        ),
        ("paper", "log") => (
            "log needs only `main_rel`: the engine log tail for its dir, capped by `max` (default 50).",
            json!({"root_id": "agent", "action": "log", "main_rel": "main.tex"}),
        ),
        _ => return None,
    };
    Some(note)
}

/// One cluster's hints, examples and token-flow notes. Every grouped tool
/// has an entry; single-purpose tools share the generic fallback.
pub(crate) fn cluster_notes(cluster: &str) -> (Vec<String>, Vec<serde_json::Value>, String) {
    use serde_json::json;
    let (hints, examples, token_flow) = match cluster {
        "session" => (
            vec![
                "Call it first: every other tool needs the root_id it registers.",
                "Grant the folder presence shows as open so the user sees your edits.",
            ],
            vec![json!({"root_id": "agent", "action": "grant", "root": "/abs/proj"})],
            "No tokens or batches: grant registers the root_id, info echoes its path. Re-granting a root_id moves it.".to_string(),
        ),
        "file" => (
            vec![
                "Read one file or list one level; escapes from the root are refused.",
                "list defaults rel to the root and stays one level deep.",
            ],
            vec![json!({"root_id": "agent", "action": "read", "rel": "main.tex"})],
            "Stateless: every call stands alone.".to_string(),
        ),
        "file_mutate" => (
            vec![
                "The only way to remove project files; replaces never go through here.",
                "A refused first delete names the absolute path: pass it back as confirm.",
            ],
            vec![json!({"root_id": "agent", "action": "delete", "rel": "draft-old.tex"})],
            "Two calls to delete: the first refusal names the path to pass back as confirm. undo takes the trash_path from a delete. A replace batch is separate: file_mutate cannot undo a replace.".to_string(),
        ),
        "structure" => (
            vec![
                "The read-only way to learn what a document holds; needs no compile.",
                "Reads saved files on disk, never the editor buffers; undefined keys return empty, not errors.",
            ],
            vec![json!({"root_id": "agent", "action": "outline", "rel": "main.tex"})],
            "Stateless readings. definition has two spellings, not a flow: kind with key, or rel with line and col.".to_string(),
        ),
        "sync_view" => (
            vec![
                "Compile first (paper start, then poll): forward and inverse need the synctex file, snippet needs the pdf.",
                "Prefer label targets for figures and tables; use with_image only for layout questions.",
            ],
            vec![json!({"root_id": "agent", "action": "snippet", "main_rel": "main.tex", "label": "tab:results"})],
            "Compile first, then read: forward and inverse need the synctex file, snippet needs the pdf. stale is true when sources changed after the compile; recompile and read again.".to_string(),
        ),
        "sync_render" => (
            vec![
                "The snippet View's own refresh; the model has no other use for it.",
                "Scale clamps to 0.5..3; region crops to a full-width band in pdf points.",
            ],
            vec![json!({"root_id": "agent", "action": "render", "main_rel": "main.tex", "page": 1})],
            "No state: renders the named page at call time. The model reads page images through sync_view snippet with_image instead.".to_string(),
        ),
        "scaffold" => (
            vec![
                "The way to create a project; create refuses a folder that is in use.",
                "Grant the returned root (session with action grant) to work in it.",
                "When prechecks or a compile says maleficium-interactive.sty is not in the TeX bundle, add_interactive_package puts the bundled copy beside the main file.",
            ],
            vec![json!({"action": "create", "template": "article", "parent_dir": "/abs/work", "name": "paper"})],
            "create returns root and main; session-grant the root to work in it. list carries no state.".to_string(),
        ),
        "presence" => (
            vec![
                "Call windows at the start of a session to meet the user where they are.",
                "Never resend a dismissed ask; a waiting ask stays up until the user answers.",
            ],
            vec![json!({"action": "windows"})],
            "windows tells you which project is open; session-grant its folder. request_open outcomes: opened (work there), dismissed (do not resend), waiting (tell the user the prompt is up; ask windows again later).".to_string(),
        ),
        "search" => (
            vec![
                "Hunts saved files; the file listing and caches are out of scope.",
                "Hits reachable from main_rel rank first.",
            ],
            vec![json!({"root_id": "agent", "action": "search", "pattern": "figure"})],
            "Stateless: pattern with regex, case_sensitive and whole_word, or find_files with query. Cap runs with max.".to_string(),
        ),
        "replace" => (
            vec![
                "Always preview before apply; keep the batch to undo.",
                "A spent token or a plan over changed files fails whole and writes nothing.",
            ],
            vec![json!({"root_id": "agent", "action": "preview", "pattern": "sec:method", "replacement": "sec:approach"})],
            "Three calls: preview returns a token, apply spends it whole (refused when any file changed since), undo takes the batch.".to_string(),
        ),
        "export_read" => (
            vec![
                "Reading state never writes; cancelling with no conversion running is an error.",
                "stamp and status need main_rel; cancel takes nothing.",
            ],
            vec![json!({"root_id": "agent", "action": "status", "main_rel": "main.tex"})],
            "Stateless readings.".to_string(),
        ),
        "export_write" => (
            vec![
                "Writes outside the project, never into it; an inside dest is refused.",
                "preview opens nothing; open previews then opens it in the OS browser.",
            ],
            vec![json!({"root_id": "agent", "action": "pdf", "main_rel": "main.tex", "dest": "/abs/paper.pdf"})],
            "Each action writes outside the project. preview writes to a scratch folder and returns its path; open previews then opens it.".to_string(),
        ),
        "widget" => (
            vec![
                "Three views of one reading: compile first (paper start, then poll); the list reads the records, status and check read the approval store.",
                "check returns approval_required as a normal result, never an error: relay its message and userAction, do not poll it.",
                "Review-like reads map here: list and status show what the user reviews; validate a runtime package with runtime_read, and only the user approves in View > Widgets.",
            ],
            vec![json!({"root_id": "agent", "action": "status", "main_rel": "main.tex"})],
            "Stateless readings of the last compile. status covers every widget and runtime at once; check covers one widget by id.".to_string(),
        ),
        "runtime_read" => (
            vec![
                "The non-destructive half of runtime authoring: drafts live in the library, reviewed in the app before anything installs.",
                "scaffold takes only name and extends or kit (no session root); validate and render take reference, with root_id for a project's installed copy.",
                "The loop: scaffold, edit the draft's files, validate, render to see it, repeat. render draws the samples/ files, so put data worth seeing there.",
                "Validate before install (runtime_install copies only a draft that validates, and installing never approves: ask the user to approve it in View > Widgets).",
            ],
            vec![json!({"action": "validate", "reference": "orbit-view@1"})],
            "scaffold returns reference and library path; validate and render by reference, or by reference with root_id for the installed copy. Each render overwrites its PNG. install stays a separate trust-gated tool.".to_string(),
        ),
        "paper" => (
            vec![
                "One cluster for the whole compile loop: start a job, poll or cancel it, then read the last run back without compiling.",
                "start returns job_id and main_rel; poll by job_id (wait_ms up to 60000) until the status leaves running; cancel by job_id.",
                "The readings map the old tools one-to-one: diagnostics reads the last compile's errors, prechecks the blockers, readiness the offline state, output the pdf stamp, log the engine log tail.",
            ],
            vec![json!({"root_id": "agent", "action": "start", "main_rel": "main.tex"})],
            "start returns a job_id to poll or cancel. poll waits up to wait_ms for a running job; the readings (diagnostics, prechecks, readiness, output, log) are stateless.".to_string(),
        ),
        _ => (
            vec!["Single-purpose tool: its description and schema are the whole contract."],
            vec![],
            "No grouped flow.".to_string(),
        ),
    };
    (
        hints.into_iter().map(Into::into).collect(),
        examples,
        token_flow,
    )
}
