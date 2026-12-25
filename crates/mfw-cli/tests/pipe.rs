//! `maleficium --mcp` as an agent runs it: a child process with stdio pipes,
//! beside an app that is a process of its own. The app is `fake-app`.
//!
//! On Linux `tests/bin/systemd-run` starts it, so that no test asks the user's
//! own systemd for anything.

mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use mfw_project::endpoint::{self, Bound, Listener, Stream};
use mfw_project::test_scratch::dir as scratch;
use mfw_project::testing::fake_engine;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};

use common::{Case, Client, DEADLINE};

/// The start of a handshake, for an app that does not answer it.
const INITIALIZE: &str = "{\"jsonrpc\": \"2.0\", \"id\": 1, \"method\": \"initialize\"}\n";

const MALEFICIUM: &str = env!("CARGO_BIN_EXE_fake-app");
/// Has no app to start.
const CLI: &str = env!("CARGO_BIN_EXE_maleficium-cli");

/// A process of `maleficium`. It is killed when dropped, but not the app it
/// started, which ends once its agents are gone.
struct App {
    process: Child,
    stdin: Option<ChildStdin>,
    /// Its stdout, which it finds closed once this is gone.
    lines: Option<mpsc::Receiver<String>>,
}

impl App {
    /// `display` is what Linux finds the desktop with.
    fn start(case: &Case, program: &str, display: &str, mode: &[&str]) -> Self {
        let own = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/bin");
        let path = std::env::var_os("PATH").unwrap_or_default();
        let path = [own].into_iter().chain(std::env::split_paths(&path));
        let mut process = Command::new(program)
            .arg("--data-dir")
            .arg(case.dirs.data())
            .arg("--engine")
            .arg(fake_engine())
            .args(mode)
            .env("PATH", std::env::join_paths(path).unwrap())
            .env("DISPLAY", display)
            .env("WAYLAND_DISPLAY", "")
            .env_remove("MFW_CACHE_DIR")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = BufReader::new(process.stdout.take().unwrap());
        let (tell, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in stdout.lines().map_while(Result::ok) {
                if tell.send(line).is_err() {
                    break;
                }
            }
        });
        Self {
            stdin: process.stdin.take(),
            lines: Some(lines),
            process,
        }
    }

    /// The app as a person opens it.
    fn open(case: &Case) -> Self {
        let mut app = Self::start(case, MALEFICIUM, "", &[]);
        assert_eq!(app.line().as_deref(), Some("open"));
        app
    }

    /// An agent that can start the app.
    fn agent(case: &Case) -> Self {
        Self::start(case, MALEFICIUM, ":nowhere", &["--mcp"])
    }

    /// An agent that cannot.
    fn alone(case: &Case) -> Self {
        Self::start(case, CLI, "", &["--mcp"])
    }

    fn info(&mut self, id: u64) -> Value {
        self.call(id, "session", json!({"action": "info"})).unwrap()
    }

    /// Checks that `info` is of an app this agent started. On Windows cargo
    /// keeps what it runs in a job, which lets no app out, so there it is of a
    /// private session that says so.
    fn started_an_app(&self, info: &Value) {
        if cfg!(windows) {
            assert_eq!(info["mode"], "private");
            assert_eq!(info["pid"], self.process.id());
            let why = info["reason"].as_str().unwrap();
            assert!(why.contains("its job keeps it"), "{why}");
        } else {
            assert_eq!(info["mode"], "window");
            assert_ne!(info["pid"], self.process.id());
        }
    }

    /// The error that answers `id`.
    fn refusal(&mut self, id: u64) {
        let error = self.reply(id)["error"].clone();
        let closed = json!({"code": -32000, "message": "Maleficium closed; retry"});
        assert_eq!(error, closed);
    }

    /// Waits for it to end by itself, and gives its stderr.
    fn ends(&mut self) -> String {
        let until = Instant::now() + DEADLINE;
        let status = loop {
            if let Some(status) = self.process.try_wait().unwrap() {
                break status;
            }
            assert!(Instant::now() < until, "it did not end");
            thread::sleep(Duration::from_millis(20));
        };
        let mut said = String::new();
        let mut stderr = self.process.stderr.take().unwrap();
        stderr.read_to_string(&mut said).unwrap();
        assert!(status.success(), "{status}: {said}");
        said
    }

    /// Hangs up, and gives what it wrote after that and its stderr.
    fn hang_up(&mut self) -> (Vec<String>, String) {
        self.stdin = None;
        let rest = std::iter::from_fn(|| self.line()).collect();
        (rest, self.ends())
    }
}

impl Client for App {
    fn send(&mut self, text: &str) {
        let stdin = self.stdin.as_mut().unwrap();
        stdin.write_all(text.as_bytes()).unwrap();
        stdin.flush().unwrap();
    }

    fn line(&mut self) -> Option<String> {
        match self.lines.as_ref().unwrap().recv_timeout(DEADLINE) {
            Ok(line) => Some(line),
            Err(RecvTimeoutError::Disconnected) => None,
            Err(RecvTimeoutError::Timeout) => panic!("no answer in time"),
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        // Most have ended already.
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

fn poll(job: &Value) -> Value {
    json!({"action": "poll", "job": job, "waitMs": 60_000})
}

/// An agent works in the open app's session. When the app is killed it is told
/// once for each call it waits for, and goes on in an app that it starts.
#[test]
fn an_agent_joins_the_app_and_outlives_it() {
    let case = Case::new("pipe-join");
    let mut app = App::open(&case);
    let mut agent = App::agent(&case);
    // No control line gets through, nor does anything else that is not MCP.
    agent.send("\nHELLO\nSHOW {\"token\": null}\n[1]\n\u{feff} ");
    agent.shake_hands("one");
    let info = agent.info(3);
    assert_eq!(info["mode"], "window");
    assert_eq!(info["reason"], Value::Null);
    assert_eq!(info["pid"], app.process.id());
    assert_eq!(info["clients"][0]["name"], "one");

    let pdf = json!([{"write": {"path": "{outdir}/main.pdf", "text": "%PDF"}}]);
    let root = agent.grant(4, "pipe-join-project", pdf);
    let start = json!({"action": "start", "rootId": root});
    let job = agent.call(5, "paper", start.clone()).unwrap()["job"].clone();
    let record = agent.call(6, "paper", poll(&job)).unwrap();
    assert_eq!(record["outcome"]["status"], "success", "{record}");

    // Short, since the killed app leaves its engine running.
    let slow = agent.grant(7, "pipe-join-slow", json!([{"sleep_ms": 10_000}]));
    let slow = json!({"action": "start", "rootId": slow});
    let job = agent.call(8, "paper", slow).unwrap()["job"].clone();
    // The first has the id of the handshake, which is over.
    for id in [1, 10, 11] {
        agent.ask(id, "paper", poll(&job));
    }
    let cancel = json!({"jsonrpc": "2.0", "method": "notifications/cancelled",
        "params": {"requestId": 10}});
    agent.send(&format!("{cancel}\n"));
    // The app has them all once a later call is answered.
    agent.info(12);
    app.process.kill().unwrap();
    app.process.wait().unwrap();
    agent.refusal(1);
    agent.refusal(11);

    let info = agent.info(13);
    agent.started_an_app(&info);
    assert_ne!(info["pid"], app.process.id());
    assert_eq!(info["clients"][0]["name"], "one");
    // The project's id still works.
    let job = agent.call(14, "paper", start).unwrap()["job"].clone();
    let record = agent.call(15, "paper", poll(&job)).unwrap();
    assert_eq!(record["outcome"]["status"], "success", "{record}");
    assert_eq!(agent.hang_up(), (vec![], String::new()));
}

/// Agents that find no app start one between them, which outlives the one that
/// started it.
#[test]
#[cfg_attr(windows, ignore = "cargo keeps what it runs in a job")]
fn two_agents_at_once_start_one_app() {
    let case = Case::new("pipe-start");
    let mut agents = ["one", "two"].map(|name| (App::agent(&case), name));
    thread::scope(|s| {
        for (agent, name) in &mut agents {
            s.spawn(|| agent.shake_hands(name));
        }
    });
    let [(mut one, _), (mut two, _)] = agents;
    let info = one.info(3);
    assert_eq!(info["mode"], "window");
    assert_ne!(info["pid"], one.process.id());
    assert_eq!(info["clients"].as_array().unwrap().len(), 2);
    assert_eq!(two.info(3)["pid"], info["pid"]);
    drop(one);
    thread::sleep(Duration::from_millis(200));
    assert_eq!(two.info(4)["pid"], info["pid"]);
    assert_eq!(two.hang_up(), (vec![], String::new()));
}

/// Without a display there is no app to start, and the agent is told so.
#[cfg(target_os = "linux")]
#[test]
fn an_agent_without_a_display_has_a_private_session() {
    let case = Case::new("pipe-display");
    let mut agent = App::start(&case, MALEFICIUM, "", &["--mcp"]);
    agent.shake_hands("blind");
    let info = agent.info(3);
    assert_eq!(info["mode"], "private");
    assert_eq!(info["reason"], "there is no display to open the app on");
}

/// An agent whose app cannot be started has a session of its own. When it and
/// an app opened later compile one main file at once, one waits for the other,
/// and the pdf is whole.
#[test]
fn a_private_session_compiles_beside_the_app() {
    let case = Case::new("pipe-beside");
    let mut private = App::alone(&case);
    private.shake_hands("private");
    let info = private.info(3);
    assert_eq!(info["mode"], "private");
    assert_eq!(info["pid"], private.process.id());
    assert_eq!(info["reason"], "maleficium-cli has no app to start");
    let _app = App::open(&case);
    assert_eq!(private.info(3)["mode"], "private");
    // One that cannot start the app still joins it.
    let mut joined = App::alone(&case);
    joined.shake_hands("joined");
    assert_eq!(joined.info(3)["mode"], "window");

    let whole = format!("%PDF{}", "x".repeat(100_000));
    let pdf = json!({"path": "{outdir}/main.pdf", "text": whole});
    let script = json!([{"write_partial": pdf}, {"sleep_ms": 2_000}, {"write": pdf}]);
    let root = private.grant(4, "pipe-beside-project", script);
    let start = json!({"action": "start", "rootId": root});
    let agents = [&mut private, &mut joined];
    let agents = agents.map(|agent| {
        let job = agent.call(5, "paper", start.clone()).unwrap()["job"].clone();
        (agent, job)
    });
    let mut waited = 0;
    for (agent, job) in agents {
        let record = agent.call(6, "paper", poll(&job)).unwrap();
        assert_eq!(record["outcome"]["status"], "success", "{record}");
        let lines = record["lines"].to_string();
        waited += usize::from(lines.contains("waiting for another compile of main.tex"));
        let output = json!({"action": "output", "rootId": root, "mainRel": "main.tex"});
        let output = agent.call(7, "paper", output).unwrap();
        assert_eq!(output["last"]["status"], "success", "{output}");
    }
    assert_eq!(waited, 1);
    let runs = scratch("pipe-beside-project").join("fake-engine.count-compile");
    assert_eq!(std::fs::read_to_string(runs).unwrap(), "2");
    let output = json!({"action": "output", "rootId": root, "mainRel": "main.tex"});
    let pdf = private.call(8, "paper", output).unwrap()["pdfPath"].clone();
    let pdf = std::fs::read_to_string(Path::new(pdf.as_str().unwrap())).unwrap();
    assert!(pdf == whole, "{} bytes", pdf.len());
}

/// An app of the test's own on the endpoint of `case`.
fn stand_in(case: &Case) -> Listener {
    match case.runtime.block_on(endpoint::bind(&case.endpoint)) {
        Ok(Bound::Host(listener)) => listener,
        _ => panic!("{} is taken", case.endpoint),
    }
}

/// The next connection and its first line.
async fn accept(app: &mut Listener) -> (String, tokio::io::BufReader<Stream>) {
    let mut stream = tokio::io::BufReader::new(app.accept().await.unwrap());
    let mut line = String::new();
    stream.read_line(&mut line).await.unwrap();
    (line, stream)
}

/// Lets the next agent in, up to its `initialize`.
async fn let_in(app: &mut Listener) -> tokio::io::BufReader<Stream> {
    let (line, mut stream) = accept(app).await;
    assert!(line.contains("ping"), "{line}");
    let pong = b"{\"jsonrpc\": \"2.0\", \"id\": 0, \"result\": {}}\n";
    stream.write_all(pong).await.unwrap();
    let mut line = String::new();
    stream.read_line(&mut line).await.unwrap();
    assert!(line.contains("initialize"), "{line}");
    stream
}

/// An app that goes while it writes an answer: the agent gets no half of it.
/// One that goes before the handshake is over leaves the agent to start again,
/// and one that ends without a word has the agent try again.
#[test]
fn half_an_answer_is_no_answer() {
    let case = Case::new("pipe-half");
    let mut app = stand_in(&case);
    let goes = case.runtime.spawn(async move {
        drop(accept(&mut app).await);
        drop(let_in(&mut app).await);
        let mut stream = let_in(&mut app).await;
        // One it was not asked for, with the id of a request, then two halves.
        let ping = "{\"jsonrpc\": \"2.0\", \"id\": 2, \"method\": \"ping\"}\n";
        let tools = ",".repeat(11);
        let tools = tools.replacen(',', "{}", 1).replace(',', ",{}");
        let hello = format!(
            "{{\"id\": 1, \"result\": {{\"serverInfo\": {{\"name\": \"maleficium\"}}}}}}\n\
             {{\"id\": 2, \"result\": {{\"tools\": [{tools}]}}}}\n{ping}"
        );
        stream.write_all(hello.as_bytes()).await.unwrap();
        for _ in 0..4 {
            stream.read_line(&mut String::new()).await.unwrap();
        }
        let half = b"{\"jsonrpc\": \"2.0\", \"id\": 3, \"resu";
        stream.write_all(half).await.unwrap();
        drop(stream);
        // It ends, and hangs up on the one that comes meanwhile.
        drop(accept(&mut app).await);
    });
    let mut agent = App::agent(&case);
    agent.send(INITIALIZE);
    agent.refusal(1);
    agent.shake_hands("half");
    assert!(agent.line().unwrap().contains("ping"));
    agent.send("{\"jsonrpc\": \"2.0\", \"id\": 2, \"result\": {}}\n");
    agent.ask(3, "session", json!({"action": "info"}));
    agent.refusal(3);
    let info = agent.info(4);
    case.runtime.block_on(goes).unwrap();
    agent.started_an_app(&info);
    assert_eq!(info["clients"][0]["name"], "half");
    assert_eq!(agent.hang_up(), (vec![], String::new()));
}

/// An app that takes connections and says nothing does not keep an agent
/// waiting for ever.
#[test]
fn an_app_that_does_not_answer_is_left_alone() {
    let case = Case::new("pipe-stuck");
    let _app = stand_in(&case);
    let mut agent = App::agent(&case);
    agent.shake_hands("alone");
    let info = agent.info(3);
    assert_eq!(info["mode"], "private");
    let why = "cannot join the app: it does not answer";
    assert_eq!(info["reason"], why);
    assert_eq!(agent.hang_up(), (vec![], String::new()));
}

/// The process ends with its agent, in the app's session and in its own: when
/// stdin closes, after the answers that are due, and when stdout does.
#[test]
fn the_pipe_ends_with_its_agent() {
    let case = Case::new("pipe-ends");
    let info = json!({"action": "info"});
    for mode in ["private", "window"] {
        let _app = (mode == "window").then(|| App::open(&case));
        let mut agent = App::alone(&case);
        agent.shake_hands("in");
        for id in 3..20 {
            agent.ask(id, "session", info.clone());
        }
        let (rest, _) = agent.hang_up();
        assert_eq!(rest.len(), 17, "{mode}: {rest:?}");

        let mut agent = App::alone(&case);
        agent.shake_hands("out");
        assert_eq!(agent.info(3)["mode"], mode);
        // The next answer has the reader close its end, and one after it finds
        // that. Stdin stays open.
        agent.lines = None;
        let until = Instant::now() + DEADLINE;
        while agent.process.try_wait().unwrap().is_none() {
            assert!(Instant::now() < until, "{mode}: it did not end");
            let ping = b"{\"jsonrpc\": \"2.0\", \"id\": 4, \"method\": \"ping\"}\n";
            // It may end in between.
            let _ = agent.stdin.as_mut().unwrap().write_all(ping);
            thread::sleep(Duration::from_millis(20));
        }
        agent.ends();
    }

    // An app that stops reading, with more on its way than the socket holds.
    let mut app = stand_in(&case);
    let mut agent = App::agent(&case);
    agent.send(INITIALIZE);
    let _stream = case.runtime.block_on(let_in(&mut app));
    agent.ask(2, "session", json!({"action": "x".repeat(600_000)}));
    agent.ask(3, "session", info);
    assert_eq!(agent.hang_up().0, [""; 0]);
}
