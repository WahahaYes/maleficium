//! The open app as the host of its data dir, with no window: what agents and
//! other launches get from its endpoint.

mod common;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use mfw_cli::Entry;
use mfw_cli::host::{HELLO, Hello, Host, Hosting, SHOW, Show};
use mfw_cli::launch::{HandOff, hand_off};
use mfw_cli::life::{Life, Stay};
use mfw_project::endpoint::{self, Bound, Stream};
use mfw_project::engine::EngineCfg;
use mfw_project::test_scratch::dir as scratch;
use mfw_project::testing::{fake_engine, fake_engine_cfg};
use mfw_service::log::{self, LogSink};
use mfw_service::{Service, ServiceConfig};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::runtime::Runtime;

use common::{Case, Client, DEADLINE};

const PATIENCE: Duration = Duration::from_secs(10);

impl Case {
    fn become_host(&self) -> Host {
        match hand_off(&self.dirs, true, PATIENCE).unwrap() {
            HandOff::BecomeHost(host) => host,
            HandOff::Open => panic!("{} has a host", self.endpoint),
        }
    }

    /// A session that logs to the data dir, on the fake engine.
    fn service(&self) -> Service {
        self.service_of(fake_engine_cfg())
    }

    fn service_of(&self, engine: EngineCfg) -> Service {
        Service::new(ServiceConfig {
            dirs: self.dirs.clone(),
            engine,
            private: None,
            log: LogSink::File {
                path: log::file(&self.dirs),
            },
        })
    }

    /// Hosts a session with a window. The receiver gets the token of each
    /// launch that has it shown.
    fn host(&self) -> (Hosting, mpsc::Receiver<Option<String>>) {
        let life = Life::new(PATIENCE);
        let window = life.stay();
        let (shown, launches) = mpsc::channel();
        let show = move |asked: Show| Ok(window.is_some() && shown.send(asked.token).is_ok());
        let hosting = self.become_host().serve(self.service(), life, show, || ());
        (hosting, launches)
    }

    fn client(&self) -> Connection<'_> {
        let stream = self.runtime.block_on(endpoint::connect(&self.endpoint));
        Connection {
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

/// One connection.
struct Connection<'a> {
    stream: BufReader<Stream>,
    runtime: &'a Runtime,
}

impl Client for Connection<'_> {
    fn send(&mut self, text: &str) {
        let sent = async {
            self.stream.write_all(text.as_bytes()).await?;
            self.stream.flush().await
        };
        self.runtime.block_on(sent).unwrap();
    }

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
}

/// Agents share the session the app hosts, whatever other clients do, and get
/// the operations of their tools alone.
#[test]
fn agents_work_in_the_hosts_session() {
    let case = Case::new("host-agents");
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

/// An agent is answered while a launch still opens the window.
#[test]
fn agents_are_answered_while_the_window_opens() {
    let case = Case::new("host-opening");
    let (opens, opening) = mpsc::channel();
    let (answered, answer) = mpsc::channel();
    let answer = Mutex::new(answer);
    let show = move |_: Show| {
        opens.send(()).unwrap();
        let answer = answer.lock().unwrap().recv_timeout(DEADLINE * 2);
        Ok(answer.is_ok())
    };
    let life = Life::new(PATIENCE);
    let hosting = case.become_host().serve(case.service(), life, show, || ());
    let mut agent = case.client();
    agent.shake_hands("agent");
    thread::scope(|s| {
        let launch = s.spawn(|| hand_off(&case.dirs, true, PATIENCE).unwrap());
        opening.recv_timeout(DEADLINE).unwrap();
        agent.call(3, "session", json!({"action": "info"})).unwrap();
        answered.send(()).unwrap();
        assert!(matches!(launch.join().unwrap(), HandOff::Open));
    });
    hosting.quit();
}

/// A launch while the app is open has its window shown, and leaves the data
/// dir as it is.
#[test]
fn a_second_launch_shows_the_window_and_writes_nothing() {
    let case = Case::new("host-second");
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
    let window = Entry::App(|_, _, _| panic!("a second app started"));
    let code = mfw_cli::run(args.to_vec(), window);
    assert_eq!(code, ExitCode::SUCCESS);
    // With the token of the shell that runs this, if it has one.
    assert!(launches.try_recv().is_ok());
    let background = [&args[..], &["--background".into()]].concat();
    assert_eq!(mfw_cli::run(background, window), ExitCode::SUCCESS);
    assert!(launches.try_recv().is_err(), "it asks for no window");
    assert_eq!(case.files(), before);
    hosting.quit();
}

/// One launch hosts, whatever became of the host before it.
#[test]
fn a_launch_hosts_when_no_app_answers() {
    let case = Case::new("host-launch");
    let bound = || match case.runtime.block_on(endpoint::bind(&case.endpoint)) {
        Ok(Bound::Host(listener)) => listener,
        _ => panic!("{} is taken", case.endpoint),
    };

    // A host that answers nothing.
    let listener = bound();
    let began = Instant::now();
    let refused = hand_off(&case.dirs, true, Duration::from_millis(300));
    let refused = refused.err().expect("no window to show and no way to host");
    assert_eq!(refused.kind(), std::io::ErrorKind::TimedOut);
    assert!(began.elapsed() < DEADLINE);
    assert!(!case.dirs.data().exists());
    drop(listener);

    // One that cannot open its window, which the launch says at once.
    let life = Life::new(PATIENCE);
    let show = |_: Show| Err("no\nscreen".to_owned());
    let hosting = case.become_host().serve(case.service(), life, show, || ());
    let refused = hand_off(&case.dirs, true, PATIENCE);
    assert_eq!(refused.err().unwrap().to_string(), "no screen");
    hosting.quit();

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
            s.spawn(move || match hand_off(dirs, true, PATIENCE).unwrap() {
                HandOff::Open => 1,
                HandOff::BecomeHost(host) => {
                    let service = Service::new(ServiceConfig::scratch());
                    let began = Instant::now();
                    let show = move |_: Show| Ok(began.elapsed() > Duration::from_millis(200));
                    let life = Life::new(PATIENCE);
                    hosts.send(host.serve(service, life, show, || ())).unwrap();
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
    let case = Case::new("host-quit");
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

/// The app ends once it had no window and no agent for the whole wait, and
/// a launch that comes as it ends hosts after it.
#[test]
fn the_app_ends_once_nobody_uses_it() {
    const WAIT: Duration = Duration::from_millis(400);
    let case = Case::new("host-life");
    let window: Arc<Mutex<Option<Stay>>> = Arc::default();
    let host = || {
        let life = Life::new(WAIT);
        let (exit, ended) = mpsc::channel();
        let (window, lives) = (window.clone(), life.clone());
        let show = move |_: Show| {
            let mut window = window.lock().unwrap();
            *window = window.take().or_else(|| lives.stay());
            Ok(window.is_some())
        };
        let exit = move || exit.send(()).unwrap();
        let hosting = case.become_host().serve(case.service(), life, show, exit);
        (hosting, ended)
    };
    let launch = |window| hand_off(&case.dirs, window, PATIENCE).unwrap();
    let still_runs = |ended: &mpsc::Receiver<()>| ended.recv_timeout(WAIT * 3).is_err();

    // Nobody ever comes.
    let began = Instant::now();
    let (hosting, ended) = host();
    ended.recv_timeout(DEADLINE).unwrap();
    assert!(began.elapsed() >= WAIT);
    // It is over, and still holds the endpoint.
    for line in [HELLO, "SHOW {\"token\": null}"] {
        let mut late = case.client();
        late.send(&format!("{line}\n"));
        assert_eq!(late.line(), None, "{line}");
    }
    assert!(window.lock().unwrap().is_none());
    thread::scope(|s| {
        let late = s.spawn(|| matches!(launch(false), HandOff::BecomeHost(_)));
        thread::sleep(WAIT);
        assert!(!late.is_finished());
        hosting.quit();
        assert!(late.join().unwrap(), "it hosts");
    });

    // A launch opens the window and then an agent comes: either is enough.
    let (hosting, ended) = host();
    assert!(matches!(launch(true), HandOff::Open));
    assert!(still_runs(&ended));
    let mut agent = case.client();
    agent.shake_hands("agent");
    let slow = json!([
        {"sleep_ms": 1500},
        {"write": {"path": "{outdir}/main.pdf", "text": "%PDF"}},
    ]);
    let root = agent.grant(3, "host-life-project", slow);
    let start = json!({"action": "start", "rootId": root});
    let job = agent.call(4, "paper", start).unwrap()["job"].clone();
    drop(window.lock().unwrap().take());
    let poll = json!({"action": "poll", "job": job, "waitMs": 60_000});
    let record = agent.call(5, "paper", poll).unwrap();
    assert_eq!(record["outcome"]["status"], "success", "{record}");
    assert!(still_runs(&ended));
    // The next launch opens a new window, and the agent leaves.
    assert!(matches!(launch(true), HandOff::Open));
    drop(agent);
    assert!(still_runs(&ended));
    let closed = Instant::now();
    drop(window.lock().unwrap().take());
    ended.recv_timeout(DEADLINE).unwrap();
    assert!(closed.elapsed() >= WAIT);
    hosting.quit();
}

/// An app without a window whose files are replaced ends once its last job did,
/// though an agent is connected.
#[test]
fn an_updated_app_without_a_window_ends() {
    let case = Case::new("host-updated");
    let dir = scratch("host-updated-engine");
    std::fs::create_dir_all(&dir).unwrap();
    let engine = dir.join("engine");
    std::fs::copy(fake_engine(), &engine).unwrap();
    let service = case.service_of(EngineCfg {
        exe: Some(engine.clone()),
        ..fake_engine_cfg()
    });
    let (exit, ended) = mpsc::channel();
    let exit = move || exit.send(()).unwrap();
    let show = |_: Show| Ok(false);
    let hosting = case
        .become_host()
        .serve(service, Life::new(PATIENCE), show, exit);
    let mut agent = case.client();
    agent.shake_hands("agent");
    let root = agent.grant(
        3,
        "host-updated-project",
        json!([{"out": "it runs"}, {"sleep_ms": 60_000}]),
    );
    let start = json!({"action": "start", "rootId": root});
    let job = agent.call(4, "paper", start.clone()).unwrap()["job"].clone();
    let poll = json!({"action": "poll", "job": job, "tail": 5, "waitMs": 100});
    let mut record = Value::Null;
    while !record.to_string().contains("it runs") {
        record = agent.call(5, "paper", poll.clone()).unwrap();
        assert!(record["outcome"].is_null(), "{record}");
    }

    // The one that runs can be moved on every system, and not written to.
    // Longer by a byte: a copy keeps the modification time on Windows.
    let mut new = std::fs::read(&engine).unwrap();
    new.push(0);
    std::fs::rename(&engine, dir.join("engine.old")).unwrap();
    std::fs::write(&engine, new).unwrap();
    let refused = agent.call(6, "paper", start).unwrap_err();
    assert!(refused.contains("was updated"), "{refused}");
    let looks = Duration::from_secs(6);
    assert!(ended.recv_timeout(looks).is_err(), "a job runs");

    let cancel = json!({"action": "cancel", "job": job});
    agent.call(7, "paper", cancel).unwrap();
    ended.recv_timeout(DEADLINE).unwrap();
    hosting.quit();
}

/// An app without a window writes to the log why it cannot start.
#[test]
fn an_app_without_a_window_logs_why_it_cannot_start() {
    let case = Case::new("host-cannot");
    let refuses = Entry::App(|_, host, window| {
        assert!(host.is_ok() && !window);
        anyhow::bail!("no room")
    });
    let args = [
        "--data-dir".into(),
        case.dirs.data().into(),
        "--background".into(),
    ];
    let code = mfw_cli::run(args.to_vec(), refuses);
    assert_eq!(code, ExitCode::FAILURE);
    let log = std::fs::read_to_string(log::file(&case.dirs)).unwrap();
    assert!(log.contains("Maleficium cannot start: no room"), "{log}");
}
