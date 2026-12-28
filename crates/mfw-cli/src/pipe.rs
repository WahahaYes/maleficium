//! `--mcp`: an agent's MCP over stdin and stdout. This process passes it on to
//! the app, which it starts when none is open, and again when the app ended.
//! Where the app cannot be started, the agent has a private session in this
//! process.

use std::cell::{Cell, RefCell};
use std::io::{self, ErrorKind};
use std::time::Duration;

use mfw_project::Dirs;
use mfw_project::endpoint::{self, Stream};
use mfw_service::Service;
use rmcp::model::RequestId;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::io::{
    AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader, ReadHalf, Stdin, Stdout,
    WriteHalf,
};
use tokio::sync::mpsc;
use tokio::time::{Instant, timeout, timeout_at};
use tokio_util::sync::CancellationToken;

use crate::launch::{PATIENCE, RETRY};
use crate::mcp;

/// How long the answers an agent is owed may take once it hung up.
const DRAIN: Duration = Duration::from_secs(5);
/// How long the runtime then gets to drop what is left. A read of stdin that
/// waits cannot be stopped, and ends with the process.
const DROP: Duration = Duration::from_secs(1);
/// How many bytes wait between the agent and a private session.
const BUFFER: usize = 64 * 1024;

/// Asks a new session whether it answers. Its id is of no request of the
/// agent's, which is not heard before the answer.
const PING: &[u8] = b"{\"jsonrpc\": \"2.0\", \"id\": 0, \"method\": \"ping\"}\n";

/// Serves MCP over the process's stdin and stdout until the agent hangs up: in
/// the session of the app on `dirs`, which `start` starts, or in the one that
/// `private` makes once it is told why there is no app to work in.
pub(crate) fn serve_stdio(
    dirs: &Dirs,
    start: impl Fn() -> Result<(), String> + Clone + Send + 'static,
    private: impl FnOnce(String) -> Service,
) -> anyhow::Result<()> {
    let runtime = crate::runtime()?;
    let served = runtime.block_on(serve(dirs, start, private));
    runtime.shutdown_timeout(DROP);
    served
}

async fn serve(
    dirs: &Dirs,
    start: impl Fn() -> Result<(), String> + Clone + Send + 'static,
    private: impl FnOnce(String) -> Service,
) -> anyhow::Result<()> {
    let mut agent = Agent {
        input: Lines::new(tokio::io::stdin()),
        output: tokio::io::stdout(),
        talk: RefCell::default(),
    };
    let (why, opening) = loop {
        // An app that ended is started again only once there is something to say.
        if !agent.speaks().await {
            return Ok(());
        }
        let opening = agent.talk.borrow().opening();
        match join(dirs, &start, &opening).await {
            Ok(session) => {
                if !agent.relay(session).await {
                    return Ok(());
                }
            }
            Err(why) => break (why, opening),
        }
    };
    let service = private(why);
    let (ours, theirs) = tokio::io::duplex(BUFFER);
    let its = service.clone();
    let serving =
        tokio::spawn(async move { mcp::serve(theirs, &its, &CancellationToken::new()).await });
    if let Ok(session) = Session::open(ours, &opening).await {
        agent.relay(session).await;
    }
    service.shutdown();
    // It has its own deadline for the calls that are left.
    serving.await?
}

/// The session of the app on `dirs`, which answered `opening`. Has `start`
/// start the app when there is none. An error says why there is no app to work
/// in.
async fn join(
    dirs: &Dirs,
    start: &(impl Fn() -> Result<(), String> + Clone + Send + 'static),
    opening: &[u8],
) -> Result<Session<Stream>, String> {
    let endpoint = endpoint::path(dirs).map_err(|e| e.to_string())?;
    let mut started = None;
    let mut until = Instant::now() + PATIENCE;
    loop {
        let answered = async { Session::open(endpoint::connect(&endpoint).await?, opening).await };
        let failed = match timeout_at(until, answered).await {
            Ok(Ok(session)) => return Ok(session),
            Ok(Err(e)) => e,
            Err(_) => io::Error::new(ErrorKind::TimedOut, "it does not answer"),
        };
        let kind = failed.kind();
        let is_absent = matches!(kind, ErrorKind::NotFound | ErrorKind::ConnectionRefused);
        match &started {
            None if is_absent => {
                let starting = tokio::task::spawn_blocking(start.clone()).await;
                started = Some(starting.unwrap_or_else(|e| Err(e.to_string())));
                until = Instant::now() + PATIENCE;
            }
            // That was one more try: a slow launcher, or another agent, may
            // have brought the app after all.
            Some(Err(why)) => return Err(why.clone()),
            // An app that is starting or ending does not answer, or hangs up.
            _ if kind != ErrorKind::PermissionDenied && Instant::now() < until => {
                tokio::time::sleep(RETRY).await;
            }
            _ if is_absent => return Err("the app was started but did not come up".to_owned()),
            _ => return Err(format!("cannot join the app: {failed}")),
        }
    }
}

/// The agent at the other end of stdin and stdout.
struct Agent {
    input: Lines<Stdin>,
    output: Stdout,
    talk: RefCell<Talk>,
}

impl Agent {
    /// Waits for the agent's next message, which [`Agent::relay`] sends on.
    /// What comes before it goes nowhere: the app would take a line such as
    /// `SHOW` for another launch's.
    async fn speaks(&mut self) -> bool {
        while self.input.fill().await {
            let line = &mut self.input.line;
            if message(line).is_some() {
                // The app knows a message by its first byte.
                let start = line.iter().position(|b| *b == b'{');
                line.drain(..start.unwrap_or(0));
                return true;
            }
            line.clear();
        }
        false
    }

    /// Passes lines both ways until the agent hangs up or the session ends, and
    /// says whether the agent is still there. It then has an answer to each of
    /// its requests, but for those that take longer than [`DRAIN`] after it
    /// hung up.
    async fn relay<S: AsyncRead + AsyncWrite>(&mut self, session: Session<S>) -> bool {
        let Self {
            input,
            output,
            talk,
        } = self;
        let Session {
            mut replies,
            mut requests,
        } = session;
        let left = Cell::new(false);
        // Without a limit: a session that takes nothing must not keep the
        // agent's hanging up from being seen.
        let (queue, mut queued) = mpsc::unbounded_channel();
        let read = async {
            while input.fill().await {
                let line = std::mem::take(&mut input.line);
                talk.borrow_mut().asked(&line);
                if queue.send(line).is_err() {
                    break;
                }
            }
        };
        let pass_on = async {
            while let Some(line) = queued.recv().await
                && send(&mut requests, &line).await.is_ok()
            {}
            // The session's last answers may still be on their way.
            std::future::pending().await
        };
        let answer = async {
            while replies.fill().await {
                if send(output, &replies.line).await.is_err() {
                    return false;
                }
                talk.borrow_mut().answered(&replies.line);
                replies.line.clear();
                if left.get() && talk.borrow().owed.is_empty() {
                    return false;
                }
            }
            true
        };
        let ended = {
            let session = async {
                tokio::select! {
                    ended = answer => ended,
                    never = pass_on => never,
                }
            };
            tokio::pin!(session);
            tokio::select! {
                ended = &mut session => ended,
                () = read => {
                    left.set(true);
                    !talk.borrow().owed.is_empty()
                        && timeout(DRAIN, session).await.unwrap_or(false)
                }
            }
        };
        if !ended {
            return false;
        }
        // Nothing more is read from the agent until it has these: what it asks
        // next is the next session's.
        let unanswered = talk.borrow_mut().cut_off();
        send(output, &unanswered).await.is_ok() && !left.get()
    }
}

/// The end of a session's stream that an agent has.
struct Session<S> {
    replies: Lines<ReadHalf<S>>,
    requests: WriteHalf<S>,
}

impl<S: AsyncRead + AsyncWrite> Session<S> {
    /// Says `opening`, and waits for its one answer, which is not the agent's.
    async fn open(stream: S, opening: &[u8]) -> io::Result<Self> {
        let (read, mut requests) = tokio::io::split(stream);
        let mut replies = Lines::new(read);
        send(&mut requests, opening).await?;
        if !replies.fill().await {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        replies.line.clear();
        Ok(Self { replies, requests })
    }
}

/// What passed between the agent and its session that a next one must know.
#[derive(Default)]
struct Talk {
    /// The ids of the agent's requests that have no answer yet.
    owed: Vec<RequestId>,
    /// The id of its `initialize`, until that is answered.
    hello: Option<RequestId>,
    /// The lines of its `initialize` and `notifications/initialized`.
    greeting: Vec<u8>,
}

impl Talk {
    /// What a new session is told first: the agent's greeting, whose answer it
    /// has already, or a ping when there is none.
    fn opening(&self) -> Vec<u8> {
        let greeted = Some(&self.greeting[..]).filter(|greeting| !greeting.is_empty());
        greeted.unwrap_or(PING).to_owned()
    }

    /// Takes note of a line of the agent's.
    fn asked(&mut self, line: &[u8]) {
        let Some(message) = message(line) else { return };
        let Some(method) = message.get("method") else {
            return;
        };
        let id = id(message.get("id"));
        match method.as_str() {
            Some("initialize") if id.is_some() => {
                self.hello.clone_from(&id);
                line.clone_into(&mut self.greeting);
            }
            Some("notifications/initialized") if !self.greeting.is_empty() => {
                self.greeting.extend(line);
            }
            // The server owes no answer to it.
            Some("notifications/cancelled") => {
                self.settle(message.get("params").and_then(|p| p.get("requestId")));
            }
            _ => {}
        }
        self.owed.extend(id);
    }

    /// Takes note of a line the agent got.
    fn answered(&mut self, line: &[u8]) {
        if let Some(message) = message(line)
            && !message.contains_key("method")
        {
            self.settle(message.get("id"));
        }
    }

    /// Nothing is owed any more to the request with this id.
    fn settle(&mut self, settled: Option<&Value>) {
        let settled = id(settled);
        if self.hello == settled {
            self.hello = None;
        }
        if let Some(i) = self.owed.iter().position(|id| Some(id) == settled.as_ref()) {
            self.owed.remove(i);
        }
    }

    /// The answers to what is owed, now that the session is gone.
    fn cut_off(&mut self) -> Vec<u8> {
        if self.hello.take().is_some() {
            // The agent was never let in, so it has to say hello again.
            self.greeting.clear();
        }
        let error = json!({"code": -32000, "message": "Maleficium closed; retry"});
        let answers = self
            .owed
            .drain(..)
            .map(|id| format!("{}\n", json!({"jsonrpc": "2.0", "id": id, "error": error})));
        answers.collect::<String>().into_bytes()
    }
}

/// The JSON object on `line`; none when it holds something else.
fn message(line: &[u8]) -> Option<Map<String, Value>> {
    let line = line.strip_prefix("\u{feff}".as_bytes()).unwrap_or(line);
    serde_json::from_slice(line).ok()
}

/// A request's id as the server reads it: `1.0` is 1. None for one it refuses,
/// which gets no answer of its own.
fn id(id: Option<&Value>) -> Option<RequestId> {
    RequestId::deserialize(id?).ok()
}

async fn send(to: &mut (impl AsyncWrite + Unpin), line: &[u8]) -> io::Result<()> {
    to.write_all(line).await?;
    to.flush().await
}

/// A stream read line by line.
struct Lines<R> {
    read: BufReader<R>,
    /// The line that is read, or its start.
    line: Vec<u8>,
}

impl<R: AsyncRead + Unpin> Lines<R> {
    fn new(read: R) -> Self {
        Self {
            read: BufReader::new(read),
            line: Vec::new(),
        }
    }

    /// Reads until `line` holds a whole one: false when the stream ended
    /// before. A call that was dropped is taken up by the next.
    async fn fill(&mut self) -> bool {
        let whole = |line: &[u8]| line.ends_with(b"\n");
        whole(&self.line)
            || self.read.read_until(b'\n', &mut self.line).await.is_ok() && whole(&self.line)
    }
}
