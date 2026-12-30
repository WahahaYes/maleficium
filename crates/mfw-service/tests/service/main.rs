//! The service, called as the window and an agent call it, on real files and
//! with the real engine. This file has the helpers and each module one area.
//! `make test` runs it.

mod compile;
mod export;
mod files;
mod history;
mod papers;
mod search;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use mfw_project::Dirs;
use mfw_project::engine::EngineCfg;
use mfw_service::api::Request;
use mfw_service::session::SessionEvent;
use mfw_service::{Attached, ClientKind, Service, ServiceConfig};
use serde_json::{Value as Json, json};
use tempfile::TempDir;

/// A paper that compiles.
const PAPER: &str = r"\documentclass{article}\begin{document}Hello\end{document}";
/// Compiles until it is cancelled.
const ENDLESS: &str = r"\documentclass{article}\begin{document}\def\x{\x}\x\end{document}";
/// The LaTeX package of interactive papers.
const PACKAGE: &str = include_str!("../../../../embed-runtime/tex/maleficium-interactive.sty");
/// The bytes of a small PNG.
const PICTURE: &[u8] = include_bytes!("../../../../src-tauri/icons/32x32.png");

/// How long a client waits for an event.
const PATIENCE: Duration = Duration::from_secs(20);

/// The operations that take no `rootId`.
const OF_NO_PROJECT: [&str; 9] = [
    "projectOpen",
    "sessionInfo",
    "jobPoll",
    "jobCancel",
    "fuzzyRank",
    "templateList",
    "templateCreate",
    "texRemovable",
    "texRemove",
];

/// A project in a temporary folder, open in the window and to an agent. Its
/// end stops every job.
struct World {
    window: Client,
    agent: Client,
    service: Service,
    engine: EngineCfg,
    /// The project's folder.
    project: PathBuf,
    /// Holds the project, and whatever a test puts beside it.
    folder: TempDir,
    /// Holds the history, the deleted files and the settings.
    data: TempDir,
}

impl World {
    /// A project that holds `files`, each a path and its text.
    #[track_caller]
    fn new(files: &[(&str, &str)]) -> Self {
        needed("MFW_ENGINE", "the engine");
        needed("MFW_TEX", "the folder of TeX files");
        let temporary = || tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        let (folder, data) = (temporary(), temporary());
        let project = folder.path().join("project");
        for (rel, text) in files {
            write(&project.join(rel), text);
        }
        let engine = EngineCfg::from_env(None);
        let service = service(&data, &engine);
        Self {
            window: Client::new(&service, ClientKind::Window, &project),
            agent: Client::new(&service, ClientKind::Agent, &project),
            service,
            engine,
            project,
            folder,
            data,
        }
    }

    /// Ends the app and starts it again.
    #[track_caller]
    fn restart(&mut self) {
        self.service.shutdown();
        self.service = service(&self.data, &self.engine);
        self.window = Client::new(&self.service, ClientKind::Window, &self.project);
        self.agent = Client::new(&self.service, ClientKind::Agent, &self.project);
    }

    /// Writes a file of the project as another program does.
    #[track_caller]
    fn write(&self, rel: &str, text: &str) {
        write(&self.project.join(rel), text);
    }

    /// The text on disk of a file of the project.
    #[track_caller]
    fn read(&self, rel: &str) -> String {
        match fs::read_to_string(self.project.join(rel)) {
            Ok(text) => text,
            Err(e) => panic!("cannot read {rel}: {e}"),
        }
    }

    /// All there is in the project and beside it, by paths such as
    /// `project/main.tex`.
    fn on_disk(&self) -> BTreeMap<String, String> {
        all_in(self.folder.path())
    }
}

impl Drop for World {
    fn drop(&mut self) {
        self.service.shutdown();
    }
}

/// A service that keeps what it knows in the folder `data`.
fn service(data: &TempDir, engine: &EngineCfg) -> Service {
    Service::new(ServiceConfig {
        dirs: Dirs::new(data.path(), &CACHE),
        engine: engine.clone(),
        private: Some("a test runs it".to_owned()),
    })
}

/// A client with the project open.
struct Client {
    attached: Attached,
    root_id: Json,
    events: Receiver<SessionEvent>,
    /// The events that came while it waited for others.
    heard: RefCell<Vec<Json>>,
}

impl Client {
    #[track_caller]
    fn new(service: &Service, kind: ClientKind, project: &Path) -> Self {
        let attached = service.attach(kind, "a test");
        let mut client = Self {
            events: attached.subscribe(),
            attached,
            root_id: Json::Null,
            heard: RefCell::default(),
        };
        let opened = client.call("projectOpen", json!({ "path": project }));
        client.root_id = opened["rootId"].clone();
        client
    }

    /// What the operation `op` answers. The project's `rootId` is added to
    /// `params`.
    #[track_caller]
    fn call(&self, op: &str, params: Json) -> Json {
        match self.send(op, &params) {
            Ok(answer) => answer,
            Err(why) => panic!("{op} {params} was refused: {why}"),
        }
    }

    /// Why the operation `op` is refused.
    #[track_caller]
    fn refused(&self, op: &str, params: Json) -> String {
        match self.send(op, &params) {
            Ok(answer) => panic!("{op} {params} was not refused, it answered {answer}"),
            Err(why) => why,
        }
    }

    #[track_caller]
    fn send(&self, op: &str, params: &Json) -> Result<Json, String> {
        let mut request = json!({ "op": op, "params": params });
        if !OF_NO_PROJECT.contains(&op) {
            request["params"]["rootId"] = self.root_id.clone();
        }
        let request: Request = self.attached.read(request).inspect_err(|why| {
            let misspelt = ["unknown ", "missing field", "invalid type"];
            let is_misspelt = misspelt.iter().any(|m| why.starts_with(m));
            assert!(!is_misspelt, "{op} {params} is no call: {why}");
        })?;
        let response = self.attached.call(request)?;
        Ok(serde_json::to_value(response).unwrap()["result"].take())
    }

    /// Compiles `main` and returns the outcome.
    #[track_caller]
    fn compile(&self, main: &str) -> Json {
        self.outcome(&self.call("compileStart", json!({ "mainRel": main })))
    }

    /// Exports the page of `main` for the Article tab and returns the outcome.
    #[track_caller]
    fn preview(&self, main: &str) -> Json {
        let preview = json!({ "mainRel": main, "open": false });
        self.outcome(&self.call("exportPreview", preview))
    }

    /// Ends the test unless the job that a call `started` ends in success.
    #[track_caller]
    fn succeeded(&self, started: &Json) {
        let outcome = self.outcome(started);
        assert_eq!(outcome["status"], "success", "{outcome}");
    }

    /// The outcome of the job that a call `started`, once it ended.
    #[track_caller]
    fn outcome(&self, started: &Json) -> Json {
        let job = &started["job"];
        let polled = self.call("jobPoll", json!({ "job": job, "waitMs": 60_000 }));
        let outcome = &polled["state"]["outcome"];
        assert!(outcome.is_object(), "the job still runs: {polled}");
        outcome.clone()
    }

    /// The PDF of the last compile of `main` that succeeded.
    #[track_caller]
    fn pdf(&self, main: &str) -> Vec<u8> {
        let mut request = json!({ "op": "outputPdfBytes", "params": { "mainRel": main } });
        request["params"]["rootId"] = self.root_id.clone();
        let request = serde_json::from_value(request).unwrap();
        self.attached.blob(request).unwrap()
    }

    /// The page of the PDF that a `line` of the main file `main` is on.
    #[track_caller]
    fn page(&self, main: &str, line: u32) -> Json {
        let place = json!({ "mainRel": main, "texRel": main, "line": line });
        self.call("syncForward", place)["page"].clone()
    }

    /// Waits for an `event` that holds all of `wanted`, before or after others.
    /// Each event counts once.
    #[track_caller]
    fn hears(&self, event: &str, mut wanted: Json) {
        wanted["event"] = event.into();
        let mut heard = self.heard.borrow_mut();
        let until = Instant::now() + PATIENCE;
        loop {
            if let Some(at) = heard.iter().position(|event| holds(event, &wanted)) {
                heard.remove(at);
                return;
            }
            let left = until.saturating_duration_since(Instant::now());
            let Ok(event) = self.events.recv_timeout(left) else {
                let heard: String = heard.iter().map(|e| format!("\n  {e}")).collect();
                panic!("not heard: {wanted}\nheard:{heard}");
            };
            heard.push(serde_json::to_value(event).unwrap());
        }
    }
}

/// Starts to compile `main.tex` and waits until the engine runs.
#[track_caller]
fn running(w: &World) -> Json {
    let started = w
        .window
        .call("compileStart", json!({ "mainRel": "main.tex" }));
    let state = json!({ "type": "running", "doing": "Running TeX ..." });
    let runs = json!({ "job": { "id": started["job"], "state": state } });
    w.window.hears("job", runs);
    started
}

/// Whether `found` has every field of `wanted`, and its lists every item.
fn holds(found: &Json, wanted: &Json) -> bool {
    match (found, wanted) {
        (Json::Object(found), Json::Object(wanted)) => wanted
            .iter()
            .all(|(key, wanted)| found.get(key).is_some_and(|f| holds(f, wanted))),
        (Json::Array(found), Json::Array(wanted)) => {
            let has = |wanted| found.iter().any(|f| holds(f, wanted));
            wanted.iter().all(has)
        }
        _ => found == wanted,
    }
}

/// The problems of a compile, one to a line.
fn problems(compiled: &Json) -> Vec<String> {
    let listed = compiled["diagnostics"].as_array().unwrap().iter();
    let text = |field: &Json| field.as_str().unwrap_or("none").to_owned();
    let line = |d: &Json| {
        let (severity, path) = (text(&d["severity"]), text(&d["path"]));
        format!("{severity} {path}:{} {}", d["line"], text(&d["message"]))
    };
    listed.map(line).collect()
}

/// The text of each file under `root`, by its path from there, and what else is a
/// folder or a link.
fn all_in(root: &Path) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    let mut folders = vec![root.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let holds = if path.is_symlink() {
                format!("a link to {}", fs::read_link(&path).unwrap().display())
            } else if path.is_dir() {
                folders.push(path.clone());
                "a folder".to_owned()
            } else {
                String::from_utf8_lossy(&fs::read(&path).unwrap()).into_owned()
            };
            let name = path.strip_prefix(root).unwrap();
            found.insert(name.to_str().unwrap().replace('\\', "/"), holds);
        }
    }
    found
}

/// Ends the test unless a compile lists the problems `wanted` once each and no
/// other. Each is its severity and place, and what else its line names.
#[track_caller]
fn lists(compiled: &Json, wanted: &[(&str, &str)]) {
    let problems = problems(compiled);
    for (place, names) in wanted {
        let is_it = |p: &&String| p.starts_with(&format!("{place} ")) && p.contains(names);
        let times = problems.iter().filter(is_it).count();
        assert_eq!(times, 1, "{place} {names} in {problems:#?}");
    }
    assert_eq!(problems.len(), wanted.len(), "{problems:#?}");
}

/// Writes a file, and the folders it lacks.
#[track_caller]
fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// Ends the test when the variable `name` does not say where `what` is: the
/// service would download the TeX files.
#[track_caller]
fn needed(name: &str, what: &str) {
    let path = std::env::var_os(name).unwrap_or_default();
    assert!(
        Path::new(&path).exists(),
        "set {name} to {what}, or run `make test`, which does: nothing is at {path:?}"
    );
}

/// The cache of every test in this run, which holds the LaTeX format. It starts
/// empty.
static CACHE: LazyLock<PathBuf> = LazyLock::new(|| {
    let cache = Path::new(env!("CARGO_TARGET_TMPDIR")).join("service-cache");
    if cache.exists() {
        fs::remove_dir_all(&cache).unwrap();
    }
    cache
});
