//! The built `maleficium`, started as a build server, an agent and the desktop
//! start it, with the real engine. It runs on Linux only: it finds processes in
//! `/proc` and gives the app a display with `xvfb-run`. `make test` runs it.
#![cfg(target_os = "linux")]

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use serde_json::{Value as Json, json};

/// How long a test waits for anything.
const PATIENCE: Duration = Duration::from_secs(60);
/// How long it waits before it looks again.
const PAUSE: Duration = Duration::from_millis(50);

const PAPER: &str = r"\documentclass{article}\title{A Paper}
    \begin{document}\maketitle Hello\end{document}";
/// Its export has one warning.
const UNTITLED: &str = r"\documentclass{article}\begin{document}Hello\end{document}";
const BROKEN: &str = r"\documentclass{article}\begin{document}\nosuchthing\end{document}";
/// Its compile runs until it is stopped.
const ENDLESS: &str = r"\documentclass{article}\begin{document}\def\x{\x}\x\end{document}";

#[test]
fn an_export_tells_how_it_ended_by_its_exit_code() {
    let w = World::new("exit-code");
    for (rel, text) in [
        ("paper.tex", PAPER),
        ("untitled.tex", UNTITLED),
        ("broken.tex", BROKEN),
    ] {
        w.write(rel, text);
    }
    let taken = "already exists: pass --overwrite";
    let warning = "\nmetadata: ";

    for (args, code, said) in [
        ("project --main paper.tex --out page", 0, "export succeeded"),
        ("project --main paper.tex --out page", 1, taken),
        ("project --main broken.tex --out b", 1, r"\nosuchthing"),
        (
            "project --main paper.tex --out project/p",
            1,
            "export failed",
        ),
        ("missing --main paper.tex --out m", 1, "does not exist"),
        ("project --main paper.tex", 2, "--out is required"),
        ("project --main paper.tex --out --tex", 2, "--tex requires"),
        ("project --main untitled.tex --out u", 0, warning),
        (
            "project --main untitled.tex --out d --deny-warnings",
            3,
            warning,
        ),
    ] {
        let (ended, stderr) = w.export(args);
        assert_eq!(ended, Some(code), "export {args}\n{stderr}");
        assert!(stderr.contains(said), "export {args}\n{stderr}");
        // Only a paper without a title has a warning.
        let warns = stderr.contains(warning);
        assert_eq!(warns, said == warning, "export {args}\n{stderr}");
    }
    assert!(w.folder.join("page/index.html").is_file());
}

#[test]
fn the_same_sources_make_the_same_page() {
    let w = World::new("same-page");
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for (from, to) in [
        ("e2e/fixtures/playground", ""),
        ("examples/widgets", "widgets"),
        ("embed-runtime/tex", ""),
    ] {
        for (rel, bytes) in files(&checkout.join(from)) {
            w.write(Path::new(to).join(rel), bytes);
        }
    }

    let [first, second] = ["first", "second"].map(|out| {
        let (ended, stderr) = w.export(&format!("project --main main.tex --out {out}"));
        assert_eq!(ended, Some(0), "{stderr}");
        files(&w.folder.join(out))
    });

    let names = |page: &BTreeMap<PathBuf, _>| page.keys().cloned().collect::<Vec<_>>();
    assert_eq!(names(&first), names(&second));
    for (name, bytes) in &first {
        assert!(*bytes == second[name], "{} differs", name.display());
    }
}

#[test]
fn an_agent_is_told_why_a_call_fails() {
    let w = World::new("agent");
    w.write("main.tex", PAPER);
    fs::write(w.folder.join("taken.zip"), "").unwrap();
    let mut agent = w.agent();

    let info = agent.call("session", json!({ "action": "info" })).unwrap();
    let reason = info["reason"].as_str().unwrap_or_default();
    assert!(reason.contains("no display"), "{info}");

    let root = agent.open(&w);
    let taken = w.folder.join("taken.zip");
    let misspelt = json!({ "pattern": "Hello", "regexp": true });
    for (tool, mut call, reason) in [
        (
            "structure",
            json!({ "action": "outline", "rel": "no.tex" }),
            "no.tex",
        ),
        ("structure", json!({ "action": "read" }), "no action read"),
        (
            "structure",
            json!({ "action": "outline", "rel": "main.tex", "file": "" }),
            "field `file`",
        ),
        (
            "search",
            json!({ "action": "search", "query": misspelt }),
            "field `regexp`",
        ),
        (
            "export_write",
            json!({ "action": "zip", "dest": taken }),
            "already exists",
        ),
    ] {
        call["rootId"] = root.clone();
        let answer = agent.call(tool, call.clone());
        let is_told = answer.as_ref().is_err_and(|why| why.contains(reason));
        assert!(is_told, "{tool} {call}: {answer:?}");
    }

    let listed = agent.ask("tools/list", json!({}));
    let listed = agent.answer(listed).unwrap();
    let tools = listed["tools"].as_array().unwrap();
    let delete = tools.iter().find(|t| t["name"] == "file_mutate").unwrap();
    let described = json!({ "tool": "file_mutate", "action": "delete" });
    let described = agent.call("describe", described).unwrap();
    for field in ["rootId", "rel", "confirm"] {
        for schema in [&delete["inputSchema"], &described["actions"][0]["params"]] {
            assert!(schema["properties"][field].is_object(), "{field}: {schema}");
        }
    }
}

#[test]
fn the_app_runs_until_its_last_agent_leaves() {
    let w = World::new("closing");
    w.write("main.tex", ENDLESS);
    let mut app = w.app();
    let (mut first, pid) = w.agent_of_app();
    let (mut last, same) = w.agent_of_app();
    assert_eq!(pid, same);
    let job = first.compiles_endless(&w);
    let engines = w.engines();
    assert_eq!(engines.len(), 1);

    first.leave();
    // Longer than an app runs that nobody uses.
    let poll = json!({ "action": "poll", "job": job, "waitMs": 12_000 });
    let polled = last.call("paper", poll);
    assert!(polled.is_ok(), "{polled:?}");
    assert_eq!(w.engines(), engines);

    last.leave();
    let ended = until("the app ends", || app.try_wait().unwrap());
    assert!(ended.success(), "{ended}");
    until("nothing runs", || w.running().is_empty().then_some(()));
}

#[test]
fn an_app_that_is_killed_leaves_no_engine() {
    let w = World::new("killed");
    w.write("main.tex", ENDLESS);
    let mut app = w.app();
    let (mut agent, pid) = w.agent_of_app();
    let job = agent.compiles_endless(&w);
    assert_eq!(w.engines().len(), 1);

    let poll = json!({ "action": "poll", "job": job, "waitMs": 60_000 });
    let poll = agent.ask_tool("paper", poll);
    // Its answer shows that the app has the poll before it.
    agent.call("session", json!({ "action": "info" })).unwrap();
    kill("-KILL", pid);
    until("the app ends", || app.try_wait().unwrap());

    let answer = agent.answer(poll);
    let retries = answer.as_ref().is_err_and(|why| why.contains("retry"));
    assert!(retries, "{answer:?}");
    until("no engine runs", || w.engines().is_empty().then_some(()));
    let info = agent.call("session", json!({ "action": "info" })).unwrap();
    assert_ne!(info["pid"], pid);
    w.write("main.tex", PAPER);
    let (ended, stderr) = w.export("project --main main.tex --out page");
    assert_eq!(ended, Some(0), "{stderr}");
}

/// A folder with a project, and the data and home folders of every program the
/// test starts. Its end kills those that still run.
struct World {
    folder: PathBuf,
}

impl World {
    /// `name` is the test's own. The folder stays after the test, and starts
    /// empty.
    fn new(name: &str) -> Self {
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("program");
        let folder = folder.join(name);
        if folder.exists() {
            fs::remove_dir_all(&folder).unwrap();
        }
        fs::create_dir_all(&folder).unwrap();
        Self { folder }
    }

    /// Writes a file of the project, and the folders it lacks.
    fn write(&self, rel: impl AsRef<Path>, bytes: impl AsRef<[u8]>) {
        let path = self.folder.join("project").join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    /// `program` in the test's folder, with no variable of the user's but the
    /// ones named here. It has no display, and does not reach systemd or the
    /// desktop: a variable that is missing would lead it to the user's own.
    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        let log = self.folder.join("stderr");
        let log = File::options().append(true).create(true).open(log);
        command
            .current_dir(&self.folder)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", &self.folder)
            .env("TMPDIR", &self.folder)
            .env("XDG_RUNTIME_DIR", &self.folder)
            .env("DBUS_SESSION_BUS_ADDRESS", "disabled:")
            .env("DISPLAY", "")
            .env("WAYLAND_DISPLAY", "")
            .env("GDK_BACKEND", "x11")
            .env("MFW_DATA_DIR", self.folder.join("data"))
            .env("MFW_ENGINE", needed("MFW_ENGINE", "the engine"))
            .env("MFW_TEX", needed("MFW_TEX", "the folder of TeX files"))
            .env("SOURCE_DATE_EPOCH", "1764000000")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log.unwrap());
        command
    }

    /// Runs `maleficium export` with `args`, and returns its exit code and what
    /// it said.
    fn export(&self, args: &str) -> (Option<i32>, String) {
        let said = self.folder.join("export");
        let mut export = self.command(PROGRAM);
        export.arg("export").args(args.split(' '));
        let mut export = export.stderr(File::create(&said).unwrap()).spawn().unwrap();
        let ended = until("the export ends", || export.try_wait().unwrap());
        (ended.code(), fs::read_to_string(said).unwrap())
    }

    /// Starts the app without a window, on a display of its own.
    fn app(&self) -> Child {
        let mut app = self.command("xvfb-run");
        app.args(["-a", PROGRAM, "--background"]).spawn().unwrap()
    }

    /// Starts an agent's `maleficium --mcp`.
    fn agent(&self) -> Agent {
        let mut agent = self.command(PROGRAM);
        agent.arg("--mcp").stdin(Stdio::piped());
        let mut program = agent.stdout(Stdio::piped()).spawn().unwrap();
        let output = BufReader::new(program.stdout.take().unwrap());
        let (send, answers) = mpsc::channel();
        std::thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                let _ = send.send(serde_json::from_str(&line).unwrap());
            }
        });
        let input = program.stdin.take().unwrap();
        let mut agent = Agent {
            program,
            input,
            answers,
            asked: 0,
        };
        let hello = json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": { "name": "a test", "version": "1" },
        });
        let hello = agent.ask("initialize", hello);
        agent.answer(hello).unwrap();
        agent.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        agent
    }

    /// An agent in the session of the app, once that is up, and the app's
    /// process id. One that comes earlier has a session of its own.
    fn agent_of_app(&self) -> (Agent, u64) {
        until("the app takes an agent", || {
            let mut agent = self.agent();
            let info = agent.call("session", json!({ "action": "info" })).unwrap();
            if info["reason"].is_null() {
                return Some((agent, info["pid"].as_u64().unwrap()));
            }
            agent.leave();
            None
        })
    }

    /// The process id and the executable of each program that the test started
    /// and that still runs, and of each that those started. They are known by
    /// their home folder.
    fn running(&self) -> Vec<(u64, PathBuf)> {
        let home = format!("HOME={}", self.folder.display());
        let entries = fs::read_dir("/proc").unwrap().map(|e| e.unwrap().path());
        let of_test = |process: PathBuf| {
            let id = process.file_name()?.to_str()?.parse().ok()?;
            let environ = fs::read(process.join("environ")).ok()?;
            let mut variables = environ.split(|byte| *byte == 0);
            let is_ours = variables.any(|variable| variable == home.as_bytes());
            is_ours.then_some((id, fs::read_link(process.join("exe")).ok()?))
        };
        entries.filter_map(of_test).collect()
    }

    /// The process ids of the engines among them.
    fn engines(&self) -> Vec<u64> {
        let engine = fs::read_link(needed("MFW_ENGINE", "the engine"));
        let engine = engine.unwrap_or_else(|_| needed("MFW_ENGINE", "the engine"));
        let running = self.running().into_iter();
        let engines = running.filter(|(_, exe)| exe.file_name() == engine.file_name());
        engines.map(|(id, _)| id).collect()
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let end = Instant::now() + PATIENCE;
        // Again, since one may have started another just before it ended.
        while Instant::now() < end {
            let left = self.running();
            if left.is_empty() {
                break;
            }
            for (id, _) in left {
                // A display that is asked to end removes its files.
                kill("-TERM", id);
            }
            std::thread::sleep(PAUSE);
        }
    }
}

const PROGRAM: &str = env!("CARGO_BIN_EXE_maleficium");

/// An agent's end of `maleficium --mcp`.
struct Agent {
    program: Child,
    input: ChildStdin,
    answers: Receiver<Json>,
    /// The id of the last request.
    asked: u64,
}

impl Agent {
    fn send(&mut self, message: &Json) {
        writeln!(self.input, "{message}").unwrap();
    }

    /// Sends a request and returns its id.
    fn ask(&mut self, method: &str, params: Json) -> u64 {
        self.asked += 1;
        let id = self.asked;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        id
    }

    /// Calls a tool and returns the request's id.
    fn ask_tool(&mut self, tool: &str, arguments: Json) -> u64 {
        self.ask(
            "tools/call",
            json!({ "name": tool, "arguments": arguments }),
        )
    }

    /// The result of the request `id`, or the reason when it is an error.
    /// Answers that come before it are dropped.
    fn answer(&self, id: u64) -> Result<Json, String> {
        let mut answer = loop {
            let answer = self.answers.recv_timeout(PATIENCE).expect("no answer");
            if answer["id"] == id {
                break answer;
            }
        };
        if answer["error"].is_object() {
            return Err(answer["error"]["message"].to_string());
        }
        let result = answer["result"].take();
        if result["isError"] == true {
            return Err(result["content"][0]["text"].to_string());
        }
        Ok(result)
    }

    /// What a call of a tool answers, or why it is refused.
    fn call(&mut self, tool: &str, arguments: Json) -> Result<Json, String> {
        let id = self.ask_tool(tool, arguments);
        Ok(self.answer(id)?["structuredContent"].take())
    }

    /// Opens the project of `world` and returns its `rootId`.
    fn open(&mut self, world: &World) -> Json {
        let grant = json!({ "action": "grant", "path": world.folder.join("project") });
        self.call("session", grant).unwrap()["rootId"].take()
    }

    /// Starts the compile of [`ENDLESS`], the project's `main.tex`, and returns
    /// its job once TeX runs. The engine then says nothing more: before, a pipe
    /// that nobody reads would end it.
    fn compiles_endless(&mut self, world: &World) -> Json {
        let root = self.open(world);
        let start = json!({ "action": "start", "rootId": root, "mainRel": "main.tex" });
        let job = self.call("paper", start).unwrap()["job"].take();
        until("TeX runs", || {
            let poll = json!({ "action": "poll", "job": job });
            let polled = self.call("paper", poll).unwrap();
            polled.to_string().contains("Running TeX").then_some(())
        });
        job
    }

    /// Hangs up.
    fn leave(self) {
        let Self {
            mut program, input, ..
        } = self;
        drop(input);
        until("the agent's program ends", || program.try_wait().unwrap());
    }
}

/// Every file in `folder`, by its path there.
fn files(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(next) = folders.pop() {
        for entry in fs::read_dir(next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let name = path.strip_prefix(folder).unwrap().to_owned();
                found.insert(name, fs::read(&path).unwrap());
            }
        }
    }
    found
}

/// Looks again and again until `look` finds something.
#[track_caller]
fn until<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + PATIENCE;
    loop {
        if let Some(found) = look() {
            return found;
        }
        assert!(Instant::now() < end, "waited too long until {what}");
        std::thread::sleep(PAUSE);
    }
}

/// Sends `signal` to the process `id`.
fn kill(signal: &str, id: u64) {
    let id = id.to_string();
    Command::new("kill").args([signal, &id]).status().unwrap();
}

/// What the variable `name` says, where `what` is. Without it the test ends:
/// the program would look for the user's own, or download the TeX files.
#[track_caller]
fn needed(name: &str, what: &str) -> PathBuf {
    let path = PathBuf::from(std::env::var_os(name).unwrap_or_default());
    assert!(
        path.exists(),
        "set {name} to {what}, or run `make test`, which does: nothing is at {path:?}"
    );
    path
}
