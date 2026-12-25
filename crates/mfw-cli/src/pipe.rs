//! `--mcp`: an agent's MCP over stdin and stdout. The agent works in the
//! session of the open app, or else in a private one in this process. When the
//! app goes away, the agent goes on in a private one.

use std::cell::{Cell, RefCell};
use std::io;
use std::time::Duration;

use mfw_project::Dirs;
use mfw_project::endpoint::{self, Stream};
use mfw_service::Service;
use serde_json::{Map, Value, json};
use tokio::io::{
    AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader, ReadHalf, Stdin, Stdout,
    WriteHalf,
};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

use crate::{host, launch, mcp};

/// How long the answers an agent is owed may take once it hung up.
const DRAIN: Duration = Duration::from_secs(5);
/// How long the runtime then gets to drop what is left. A read of stdin that
/// waits cannot be stopped, and ends with the process.
const DROP: Duration = Duration::from_secs(1);
/// How many bytes wait between the agent and a private session.
const BUFFER: usize = 64 * 1024;

/// Serves MCP over the process's stdin and stdout until the agent hangs up: in
/// the session of the app that is open on `app`, or in the one `private` makes.
pub(crate) fn serve_stdio(
    app: Option<Dirs>,
    private: impl FnOnce() -> Service,
) -> anyhow::Result<()> {
    let runtime = crate::runtime()?;
    let served = runtime.block_on(serve(app, private));
    runtime.shutdown_timeout(DROP);
    served
}

async fn serve(app: Option<Dirs>, private: impl FnOnce() -> Service) -> anyhow::Result<()> {
    let mut agent = Agent {
        input: Lines::new(tokio::io::stdin()),
        output: tokio::io::stdout(),
        talk: RefCell::default(),
    };
    // The app cuts off a connection that says nothing, so it is looked for
    // once there is something to say.
    if !agent.speaks().await {
        return Ok(());
    }
    if let Some(dirs) = app
        && let Some(stream) = join(&dirs).await
        && let End::Agent = agent.relay(Session::new(stream)).await
    {
        return Ok(());
    }
    let service = private();
    let (ours, theirs) = tokio::io::duplex(BUFFER);
    let its = service.clone();
    let serving =
        tokio::spawn(async move { mcp::serve(theirs, &its, &CancellationToken::new()).await });
    let mut session = Session::new(ours);
    let greeting = agent.talk.borrow().greeting.clone();
    session.greet(&greeting).await;
    agent.relay(session).await;
    service.shutdown();
    match timeout(DRAIN, serving).await {
        Ok(served) => served?,
        Err(_) => Ok(()),
    }
}

/// A connection to the app that is open on `dirs`; none when there is no app,
/// or none that can be reached, and then stderr says why.
async fn join(dirs: &Dirs) -> Option<Stream> {
    let joined = async {
        let endpoint = endpoint::path(dirs)?;
        // An app that is starting, closing or stuck takes connections too.
        launch::hello(&endpoint).await?;
        endpoint::connect(&endpoint).await
    };
    let joined = timeout(launch::PATIENCE, joined).await.unwrap_or_else(|_| {
        let why = "it does not answer";
        Err(io::Error::new(io::ErrorKind::TimedOut, why))
    });
    match joined {
        Ok(stream) => Some(stream),
        Err(e) => {
            use io::ErrorKind::{ConnectionRefused, NotFound};
            if !matches!(e.kind(), NotFound | ConnectionRefused) {
                host::tell(format_args!(
                    "cannot join the open app, so this session is private: {e}"
                ));
            }
            None
        }
    }
}

/// Who ended a [`Agent::relay`].
enum End {
    Agent,
    Session,
}

/// The agent at the other end of stdin and stdout.
struct Agent {
    input: Lines<Stdin>,
    output: Stdout,
    talk: RefCell<Talk>,
}

impl Agent {
    /// Waits for the agent's first message, which [`Agent::relay`] sends on.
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

    /// Passes lines both ways until the agent hangs up or the session ends.
    /// The agent then has an answer to each of its requests, but for those
    /// that take longer than [`DRAIN`] after it hung up.
    async fn relay<S: AsyncRead + AsyncWrite>(&mut self, session: Session<S>) -> End {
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
        let up = async {
            while input.fill().await {
                let line = std::mem::take(&mut input.line);
                talk.borrow_mut().asked(&line);
                if send(&mut requests, &line).await.is_err() {
                    // Its last answers may still be on their way.
                    std::future::pending::<()>().await;
                }
            }
        };
        let down = async {
            while replies.fill().await {
                if send(output, &replies.line).await.is_err() {
                    return End::Agent;
                }
                talk.borrow_mut().answered(&replies.line);
                replies.line.clear();
                if left.get() && talk.borrow().owed.is_empty() {
                    return End::Agent;
                }
            }
            End::Session
        };
        let end = {
            tokio::pin!(down);
            tokio::select! {
                end = &mut down => end,
                () = up => {
                    left.set(true);
                    if talk.borrow().owed.is_empty() {
                        return End::Agent;
                    }
                    timeout(DRAIN, down).await.unwrap_or(End::Agent)
                }
            }
        };
        if let End::Agent = end {
            return end;
        }
        // Nothing more is read from the agent until it has these: what it asks
        // next is the next session's.
        let unanswered = talk.borrow_mut().cut_off();
        if send(output, &unanswered).await.is_err() || left.get() {
            return End::Agent;
        }
        End::Session
    }
}

/// The end of a session's stream that an agent has.
struct Session<S> {
    replies: Lines<ReadHalf<S>>,
    requests: WriteHalf<S>,
}

impl<S: AsyncRead + AsyncWrite> Session<S> {
    fn new(stream: S) -> Self {
        let (read, requests) = tokio::io::split(stream);
        Self {
            replies: Lines::new(read),
            requests,
        }
    }

    /// Says `greeting`, whose answers the agent has already.
    async fn greet(&mut self, greeting: &[Vec<u8>]) {
        for line in greeting {
            if send(&mut self.requests, line).await.is_err() {
                // The relay finds that the session ended.
                return;
            }
            let Some(id) = request_id(line) else { continue };
            while self.replies.fill().await {
                let line = std::mem::take(&mut self.replies.line);
                if reply_id(&line).as_ref() == Some(&id) {
                    break;
                }
            }
        }
    }
}

/// What passed between the agent and its session that a next one must know.
#[derive(Default)]
struct Talk {
    /// The ids of the agent's requests that have no answer yet.
    owed: Vec<Value>,
    /// The agent's `initialize`, then its `notifications/initialized`.
    greeting: Vec<Vec<u8>>,
}

impl Talk {
    /// Takes note of a line of the agent's.
    fn asked(&mut self, line: &[u8]) {
        let Some(message) = message(line) else { return };
        let Some(method) = message.get("method") else {
            return;
        };
        match method.as_str() {
            Some("initialize") => self.greeting = vec![line.to_owned()],
            Some("notifications/initialized") => self.greeting.push(line.to_owned()),
            // The server owes no answer to it.
            Some("notifications/cancelled") => {
                let cancelled = message.get("params").and_then(|p| p.get("requestId"));
                self.settle(cancelled.unwrap_or(&Value::Null));
            }
            _ => {}
        }
        self.owed.extend(message.get("id").cloned());
    }

    /// Takes note of a line the agent got.
    fn answered(&mut self, line: &[u8]) {
        if let Some(id) = reply_id(line) {
            self.settle(&id);
        }
    }

    fn settle(&mut self, id: &Value) {
        if let Some(i) = self.owed.iter().position(|owed| owed == id) {
            self.owed.remove(i);
        }
    }

    /// The answers to what is owed, now that the session is gone.
    fn cut_off(&mut self) -> Vec<u8> {
        let owed = std::mem::take(&mut self.owed);
        let hello = self.greeting.first().and_then(|line| request_id(line));
        if hello.is_some_and(|id| owed.contains(&id)) {
            // The agent was never let in, so it has to say hello again.
            self.greeting.clear();
        }
        let error = json!({"code": -32000, "message": "Maleficium closed; retry"});
        let answers = owed
            .iter()
            .map(|id| format!("{}\n", json!({"jsonrpc": "2.0", "id": id, "error": error})));
        answers.collect::<String>().into_bytes()
    }
}

/// The JSON object on `line`; none when it holds something else.
fn message(line: &[u8]) -> Option<Map<String, Value>> {
    let line = line.strip_prefix("\u{feff}".as_bytes()).unwrap_or(line);
    serde_json::from_slice(line).ok()
}

/// The id of the request on `line`.
fn request_id(line: &[u8]) -> Option<Value> {
    let mut message = message(line)?;
    message.get("method")?;
    message.remove("id")
}

/// The id of the request that `line` answers.
fn reply_id(line: &[u8]) -> Option<Value> {
    let mut message = message(line)?;
    let answers = !message.contains_key("method");
    message.remove("id").filter(|_| answers)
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
