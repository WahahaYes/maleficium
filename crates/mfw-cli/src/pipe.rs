//! `--mcp`: an agent's MCP over stdin and stdout. The agent works in the
//! session of the open app, or else in a private one in this process. When the
//! app goes away, the agent goes on in a private one.

use std::cell::{Cell, RefCell};
use std::io;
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
        && !agent.relay(Session::new(stream)).await
    {
        return Ok(());
    }
    let service = private();
    let (ours, theirs) = tokio::io::duplex(BUFFER);
    let its = service.clone();
    let serving =
        tokio::spawn(async move { mcp::serve(theirs, &its, &CancellationToken::new()).await });
    let mut session = Session::new(ours);
    let greeting = agent.talk.take().greeting;
    session.greet(&greeting).await;
    agent.relay(session).await;
    service.shutdown();
    // It has its own deadline for the calls that are left.
    serving.await?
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
    fn new(stream: S) -> Self {
        let (read, requests) = tokio::io::split(stream);
        Self {
            replies: Lines::new(read),
            requests,
        }
    }

    /// Says `greeting`, whose one answer the agent has already.
    async fn greet(&mut self, greeting: &[u8]) {
        // The relay finds a session that ended.
        if !greeting.is_empty() && send(&mut self.requests, greeting).await.is_ok() {
            self.replies.fill().await;
            self.replies.line.clear();
        }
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
