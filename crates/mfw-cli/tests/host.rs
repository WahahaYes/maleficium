//! The open app as the host of its data dir, with no window: what agents and
//! other launches get from its endpoint.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use mfw_cli::Entry;
use mfw_cli::host::{HELLO, Hello, Host, Hosting, SHOW};
use mfw_cli::launch::{HandOff, hand_off};
use mfw_project::Dirs;
use mfw_project::endpoint::{self, Bound, Endpoint, Stream};
use mfw_project::test_scratch::dir as scratch;
use mfw_service::log::{self, LogSink};
use mfw_service::{Service, ServiceConfig};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::runtime::Runtime;

/// How long anything here may take before the test fails.
const DEADLINE: Duration = Duration::from_secs(30);
const PATIENCE: Duration = Duration::from_secs(10);

/// A data dir of this test's own, and what its clients run in.
struct Case {
    dirs: Dirs,
    endpoint: Endpoint,
    runtime: Runtime,
}

impl Case {
    fn new(name: &str) -> Self {
        let dirs = Dirs::under(&scratch(&format!("host-{name}")));
        Self {
            endpoint: endpoint::path(&dirs).unwrap(),
            runtime: Runtime::new().unwrap(),
            dirs,
        }
    }

    fn become_host(&self) -> Host {
        match hand_off(&self.dirs, PATIENCE).unwrap() {
            HandOff::BecomeHost(host) => host,
            HandOff::Shown => panic!("{} has a host", self.endpoint),
        }
    }

    /// Hosts a session that logs to the data dir, on the fake engine. The
    /// receiver gets the token of each launch that has the window shown.
    fn host(&self) -> (Hosting, mpsc::Receiver<Option<String>>) {
        let host = self.become_host();
        let service = Service::new(ServiceConfig {
            dirs: self.dirs.clone(),
            hosted: true,
            log: LogSink::File {
                path: log::file(&self.dirs),
            },
            ..ServiceConfig::scratch()
        });
        let (shown, launches) = mpsc::channel();
        let hosting = host.serve(service, move |asked| shown.send(asked.token).is_ok());
        (hosting, launches)
    }

    fn client(&self) -> Client<'_> {
        let stream = self.runtime.block_on(endpoint::connect(&self.endpoint));
        Client {
            stream: BufReader::new(stream.unwrap()),
            runtime: &self.runtime,
        }
    }

    /// Every file in the data dir, with its bytes.
    fn files(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        fn walk(dir: &Path, all: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, all);
                } else {
                    let bytes = std::fs::read(&path).unwrap();
                    all.insert(path, bytes);
                }
            }
        }
        let mut all = BTreeMap::new();
        walk(self.dirs.data(), &mut all);
        all
    }
}

impl Drop for Case {
    fn drop(&mut self) {
        #[cfg(unix)]
        let _ = std::fs::remove_file(Path::new(&self.endpoint.to_string()).with_extension("lock"));
    }
}

/// One connection.
struct Client<'a> {
    stream: BufReader<Stream>,
    runtime: &'a Runtime,
}

impl Client<'_> {
    fn send(&mut self, text: &str) {
        let sent = async {
            self.stream.write_all(text.as_bytes()).await?;
            self.stream.flush().await
        };
        self.runtime.block_on(sent).unwrap();
    }

    /// The next line, or none when the host closed the connection.
    fn line(&mut self) -> Option<String> {
        let mut line = String::new();
        let read = self.stream.read_line(&mut line);
        let read = self
            .runtime
            .block_on(async { tokio::time::timeout(DEADLINE, read).await });
        match read.expect("an answer in time") {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(line.trim_end().to_owned()),
        }
    }

    fn reply(&mut self, id: u64) -> Value {
        let line = self.line().expect("a reply");
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["id"], id, "{reply}");
        reply
    }

    /// Says hello as the agent `name`, all in one write.
    fn shake_hands(&mut self, name: &str) {
        let hello = json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": name, "version": "0"},
        });
        let messages = [
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": hello}),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
        ];
        self.send(&messages.map(|m| format!("{m}\n")).concat());
        assert_eq!(self.reply(1)["result"]["serverInfo"]["name"], "maleficium");
        let tools = self.reply(2)["result"]["tools"].clone();
        assert_eq!(tools.as_array().unwrap().len(), 11);
    }

    fn ask(&mut self, id: u64, tool: &str, args: Value) {
        let params = json!({"name": tool, "arguments": args});
        let call = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": params});
        self.send(&format!("{call}\n"));
    }

    /// What a tool answers, or why it refuses.
    fn call(&mut self, id: u64, tool: &str, args: Value) -> Result<Value, String> {
        self.ask(id, tool, args);
        let reply = self.reply(id);
        let result = &reply["result"];
        if result["isError"] == false {
            Ok(result["structuredContent"].clone())
        } else {
            Err(reply.to_string())
        }
    }

    /// Opens a project of one main file, whose compiles play `script`, and
    /// gives its id.
    fn grant(&mut self, id: u64, name: &str, script: Value) -> Value {
        let project = scratch(name);
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("main.tex"), "Hi\n").unwrap();
        let script = json!({ "compile": script }).to_string();
        std::fs::write(project.join("fake-engine.jsonl"), script).unwrap();
        let grant = json!({"action": "grant", "path": project});
        self.call(id, "session", grant).unwrap()["rootId"].clone()
    }
}

/// Agents share the session the app hosts, whatever other clients do, and get
/// the operations of their tools alone.
#[test]
fn agents_work_in_the_hosts_session() {
    let case = Case::new("agents");
    let (hosting, _launches) = case.host();
    // Clients that say nothing, half a line, something unknown or too much.
    let _silent = case.client();
    let mut half = case.client();
    half.send("SHO");
    let endless = "x".repeat(2 << 20);
    for line in ["QUIT\n", "SHOW\n", "SHOW now\n", "\n"] {
        let mut client = case.client();
        client.send(line);
        assert_eq!(client.line(), None, "{line:?}");
    }
    let mut long = case.client();
    // The host may hang up while this is written.
    let _ = case
        .runtime
        .block_on(long.stream.write_all(endless.as_bytes()));
    assert_eq!(long.line(), None);

    let (mut one, mut two) = (case.client(), case.client());
    one.shake_hands("one");
    two.shake_hands("two");
    let pdf = json!([{"write": {"path": "{outdir}/main.pdf", "text": "%PDF"}}]);
    let root = one.grant(3, "host-agents-project", pdf);
    let start = json!({"action": "start", "rootId": root});
    let job = two.call(3, "paper", start).unwrap()["job"].clone();
    let poll = json!({"action": "poll", "job": job, "waitMs": 60_000});
    let record = one.call(4, "paper", poll).unwrap();
    assert_eq!(record["outcome"]["status"], "success", "{record}");

    let info = one.call(5, "session", json!({"action": "info"})).unwrap();
    assert_eq!(info["mode"], "window");
    assert_eq!(info["pid"], std::process::id());
    let clients = info["clients"].as_array().unwrap();
    let names: Vec<_> = clients.iter().map(|c| &c["name"]).collect();
    assert_eq!(names, ["one", "two"]);

    // The window's own operations are no tool, no action and no method.
    let text = json!({"rootId": root, "rel": "main.tex", "text": "x"});
    let mut save = text.clone();
    save["action"] = json!("save");
    assert!(one.call(6, "file", save).is_err());
    assert!(one.call(7, "fileSave", text.clone()).is_err());
    let method = json!({"jsonrpc": "2.0", "id": 8, "method": "fileSave", "params": text});
    one.send(&format!("{method}\n"));
    assert!(one.reply(8)["error"].is_object());
    let main = scratch("host-agents-project").join("main.tex");
    assert_eq!(std::fs::read_to_string(main).unwrap(), "Hi\n");

    // One agent's end is not the other's.
    drop(two);
    let info = || json!({"action": "info"});
    let until = Instant::now() + DEADLINE;
    let mut id = 9;
    while one.call(id, "session", info()).unwrap()["clients"]
        .as_array()
        .unwrap()
        .len()
        > 1
    {
        assert!(Instant::now() < until, "the agent that left is still there");
        thread::sleep(Duration::from_millis(20));
        id += 1;
    }
    hosting.quit();
    assert_eq!(one.line(), None);
}

/// A launch while the app is open has its window shown, and leaves the data
/// dir as it is.
#[test]
fn a_second_launch_shows_the_window_and_writes_nothing() {
    let case = Case::new("second");
    let (hosting, launches) = case.host();
    let mut client = case.client();
    client.send(&format!("{HELLO}\n"));
    let hello: Hello = serde_json::from_str(&client.line().unwrap()).unwrap();
    let version = env!("CARGO_PKG_VERSION").to_owned();
    let pid = std::process::id();
    assert_eq!(hello, Hello { pid, version });
    assert_eq!(client.line(), None);
    let mut client = case.client();
    client.send(&format!("{SHOW} {{\"token\": \"t\"}}\n"));
    assert_eq!(client.line().as_deref(), Some("OK"));
    assert_eq!(launches.try_recv(), Ok(Some("t".to_owned())));
    for odd in [String::new(), "a\0b".to_owned(), "x".repeat(5000)] {
        let mut client = case.client();
        client.send(&format!("{SHOW} {}\n", json!({"token": odd})));
        assert_eq!(client.line().as_deref(), Some("OK"));
        assert_eq!(launches.try_recv(), Ok(None), "no desktop's token");
    }

    let before = case.files();
    assert_eq!(before.len(), 1, "the log");
    let args = [OsString::from("--data-dir"), case.dirs.data().into()];
    let window = Entry::App(|_, _| panic!("a second window opened"));
    let code = mfw_cli::run(args.to_vec(), window);
    assert_eq!(code, ExitCode::SUCCESS);
    // With the token of the shell that runs this, if it has one.
    assert!(launches.try_recv().is_ok());
    assert_eq!(case.files(), before);
    hosting.quit();
}

/// One launch hosts, whatever became of the host before it.
#[test]
fn a_launch_hosts_when_no_app_answers() {
    let case = Case::new("launch");
    let bound = || match case.runtime.block_on(endpoint::bind(&case.endpoint)) {
        Ok(Bound::Host(listener)) => listener,
        _ => panic!("{} is taken", case.endpoint),
    };

    // A host that answers nothing.
    let listener = bound();
    let began = Instant::now();
    let refused = hand_off(&case.dirs, Duration::from_millis(300));
    let refused = refused.err().expect("no window to show and no way to host");
    assert_eq!(refused.kind(), std::io::ErrorKind::TimedOut);
    assert!(began.elapsed() < DEADLINE);
    assert!(!case.dirs.data().exists());
    drop(listener);

    // One that goes after it said who it is.
    let mut listener = bound();
    let goes = case.runtime.spawn(async move {
        loop {
            let mut stream = listener.accept().await.unwrap();
            let mut line = [0; HELLO.len() + 1];
            if stream.read_exact(&mut line).await.is_ok() {
                let hello = b"{\"pid\": 1, \"version\": \"0\"}\n";
                stream.write_all(hello).await.unwrap();
                return;
            }
        }
    });
    drop(case.become_host());
    case.runtime.block_on(goes).unwrap();

    // Two launches at once: the one that loses waits for the other's window.
    let (hosts, hosting) = mpsc::channel();
    let shown = thread::scope(|s| {
        let launch = || {
            let hosts = hosts.clone();
            let dirs = &case.dirs;
            s.spawn(move || match hand_off(dirs, PATIENCE).unwrap() {
                HandOff::Shown => 1,
                HandOff::BecomeHost(host) => {
                    let service = Service::new(ServiceConfig::scratch());
                    let began = Instant::now();
                    let show = move |_| began.elapsed() > Duration::from_millis(200);
                    hosts.send(host.serve(service, show)).unwrap();
                    0
                }
            })
        };
        let both = [launch(), launch()];
        both.map(|l| l.join().unwrap()).iter().sum::<i32>()
    });
    assert_eq!(shown, 1);
    assert_eq!(hosting.try_iter().map(Hosting::quit).count(), 1);
}

/// Quitting stops a running compile, tells the agent that waits for it, and
/// frees the endpoint.
#[test]
fn quitting_ends_the_agents_and_their_jobs() {
    let case = Case::new("quit");
    let (hosting, _launches) = case.host();
    let _silent = case.client();
    let mut agent = case.client();
    agent.shake_hands("agent");
    let root = agent.grant(3, "host-quit-project", json!([{"sleep_ms": 60_000}]));
    let start = json!({"action": "start", "rootId": root});
    let job = agent.call(4, "paper", start).unwrap()["job"].clone();
    agent.ask(
        5,
        "paper",
        json!({"action": "poll", "job": job, "waitMs": 60_000}),
    );
    // The poll is under way once a later call is answered.
    agent.call(6, "session", json!({"action": "info"})).unwrap();

    let began = Instant::now();
    hosting.quit();
    let took = began.elapsed();
    assert!(took < Duration::from_secs(5), "{took:?}");
    let record = agent.reply(5)["result"]["structuredContent"].clone();
    assert_eq!(record["outcome"]["status"], "cancelled", "{record}");
    assert_eq!(agent.line(), None);
    drop(case.become_host());
}
