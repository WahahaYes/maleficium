//! The open app's end of the endpoint. The first line of a connection says
//! what it is: an agent's MCP messages, or a control line of another launch,
//! which gets one line back.

use std::io::{self, Write};
use std::sync::Arc;
use std::time::Duration;

use mfw_project::endpoint::{self, Listener, Stream};
use mfw_service::Service;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncWrite, AsyncWriteExt};
use tokio::runtime::Runtime;
use tokio::task::{JoinHandle, JoinSet, block_in_place};
use tokio_util::sync::CancellationToken;

use crate::life::Life;
use crate::mcp;

/// Asks who the host is: a [`Hello`] comes back.
pub const HELLO: &str = "HELLO";
/// With a [`Show`] after a space, asks for the window: [`OK`] comes back when
/// it shows and the app is not ending, and [`NO`] with the reason after a space
/// when it cannot open.
pub const SHOW: &str = "SHOW";
pub(crate) const OK: &str = "OK";
pub(crate) const NO: &str = "NO";

/// How many bytes the first line may have.
pub(crate) const LONGEST_LINE: u64 = 1024 * 1024;
/// How long a connection may take to send it.
const FIRST_LINE: Duration = Duration::from_secs(10);
/// How long to wait after a connection could not be accepted. The reason, such
/// as too many open files, would come back at once.
const PAUSE: Duration = Duration::from_secs(1);
/// How often the endpoint is marked as in use.
const TOUCH: Duration = Duration::from_secs(60 * 60);
/// How often an app without a window looks whether it was updated.
const LOOK: Duration = Duration::from_secs(5);
/// How long the connections get to end: an agent's calls have 2 s of it.
const DRAIN: Duration = Duration::from_secs(4);
/// How long the runtime then gets to drop what is left.
const DROP: Duration = Duration::from_secs(1);

/// Which app the host is.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    pub pid: u32,
    pub version: String,
}

/// What a launch says to have the window shown.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Show {
    /// The desktop's permission for the window to take the focus.
    pub token: Option<String>,
}

/// Whether `token` can be a desktop's. GTK passes any on to the desktop
/// unchecked, and one that is too long would cost the app its connection to it.
pub(crate) fn is_token(token: &str) -> bool {
    (1..=1000).contains(&token.len()) && !token.contains(char::is_control)
}

/// Has the window shown, opening it when there is none, and says whether it is,
/// or why it cannot open.
type ShowWindow = Arc<dyn Fn(Show) -> Result<bool, String> + Send + Sync>;

/// What a first line asks for.
enum Line {
    /// The line is an MCP message.
    Mcp,
    Hello,
    Show(Show),
}

impl Line {
    /// None for a line that asks for nothing known.
    fn parse(line: &str) -> Option<Self> {
        if line.starts_with('{') {
            return Some(Self::Mcp);
        }
        if line == HELLO {
            return Some(Self::Hello);
        }
        let show = line.strip_prefix(SHOW)?.strip_prefix(' ')?;
        let Show { token } = serde_json::from_str(show).ok()?;
        let token = token.filter(|token| is_token(token));
        Some(Self::Show(Show { token }))
    }
}

/// The endpoint, held by this process, and the runtime it runs in.
pub struct Host {
    // Dropped before the runtime it needs.
    listener: Listener,
    runtime: Runtime,
}

impl Host {
    pub(crate) fn new(runtime: Runtime, listener: Listener) -> Self {
        Self { listener, runtime }
    }

    /// Lets agents and other launches in. An agent joins `service`, and keeps
    /// `life` going while it is connected; a launch has `show` called, from
    /// any thread. `exit` is called once nobody uses the app, or an update
    /// takes its place, and has to lead to [`Hosting::quit`].
    pub fn serve(
        self,
        service: Service,
        life: Life,
        show: impl Fn(Show) -> Result<bool, String> + Send + Sync + 'static,
        exit: impl FnOnce() + Send + 'static,
    ) -> Hosting {
        let stop = CancellationToken::new();
        let door = Door {
            service: service.clone(),
            life: life.clone(),
            show: Arc::new(show),
            stop: stop.clone(),
        };
        let accepting = self.runtime.spawn(accept(self.listener, door));
        let (used, quits, updated) = (life.clone(), stop.clone(), service.clone());
        self.runtime.spawn(async move {
            let over = async {
                tokio::select! {
                    () = used.unused() => {}
                    // An agent's next message starts the installed app.
                    () = gives_way(&updated) => used.end(),
                }
            };
            if quits.run_until_cancelled(over).await.is_some() {
                exit();
            }
        });
        Hosting {
            accepting,
            runtime: self.runtime,
            service,
            life,
            stop,
        }
    }
}

/// A host that lets connections in.
pub struct Hosting {
    accepting: JoinHandle<()>,
    runtime: Runtime,
    service: Service,
    life: Life,
    stop: CancellationToken,
}

impl Hosting {
    /// Ends the session: its jobs stop, the agents get the answers that are
    /// left and are cut off, and the endpoint is free. Every step has a
    /// deadline.
    pub fn quit(self) {
        self.life.end();
        // Before the agents go, since one may wait for a job.
        self.service.shutdown();
        self.stop.cancel();
        let ended = async { tokio::time::timeout(DRAIN, self.accepting).await };
        if let Err(e) = self.runtime.block_on(ended) {
            tell(format_args!("the agents did not leave: {e}"));
        }
        self.runtime.shutdown_timeout(DROP);
    }
}

/// What a connection comes in to.
#[derive(Clone)]
struct Door {
    service: Service,
    life: Life,
    show: ShowWindow,
    stop: CancellationToken,
}

/// Waits until the session should end for an update.
async fn gives_way(service: &Service) {
    while !service.gives_way() {
        tokio::time::sleep(LOOK).await;
    }
}

/// Accepts connections until the door's `stop`, each served in a task of its
/// own, then waits for them to end and lets go of the endpoint.
async fn accept(mut listener: Listener, door: Door) {
    let stop = door.stop.clone();
    let mut connections = JoinSet::new();
    let mut touch = tokio::time::interval(TOUCH);
    loop {
        tokio::select! {
            () = stop.cancelled() => break,
            Some(_) = connections.join_next() => {}
            _ = touch.tick() => {
                if let Err(e) = listener.touch() {
                    tell(format_args!("cannot mark the endpoint as in use: {e}"));
                }
            }
            accepted = listener.accept() => match accepted {
                Ok(stream) => {
                    let door = door.clone();
                    connections.spawn(async move {
                        if let Err(e) = serve_connection(stream, &door).await {
                            tell(format_args!("a connection ended: {e:#}"));
                        }
                    });
                }
                Err(e) => {
                    tell(format_args!("cannot accept a connection: {e}"));
                    stop.run_until_cancelled(tokio::time::sleep(PAUSE)).await;
                }
            },
        }
    }
    while connections.join_next().await.is_some() {}
}

/// Serves one connection until it ends or `stop`. A client that sends no first
/// line in time, one too long or an unknown one is cut off, and so is one that
/// comes once the app's life is over: a launch tries again until it can host.
async fn serve_connection(stream: Stream, door: &Door) -> anyhow::Result<()> {
    let Door {
        service,
        life,
        show,
        stop,
    } = door;
    let first = endpoint::read_first_line(stream, LONGEST_LINE);
    let first = stop.run_until_cancelled(tokio::time::timeout(FIRST_LINE, first));
    let Some(Ok(Ok((line, mut stream)))) = first.await else {
        return Ok(());
    };
    match Line::parse(&line) {
        Some(Line::Mcp) => {
            if let Some(_stay) = life.stay() {
                mcp::serve(stream, service, stop).await?;
            }
        }
        Some(Line::Hello) if !life.is_over() => {
            let hello = Hello {
                pid: std::process::id(),
                version: env!("CARGO_PKG_VERSION").to_owned(),
            };
            reply(&mut stream, &serde_json::to_string(&hello)?).await?;
        }
        // Opening takes a while, and the agents' I/O goes on meanwhile.
        Some(Line::Show(asked)) => match block_in_place(|| show(asked)) {
            // A window that goes with the app is none.
            Ok(true) if !life.is_over() => reply(&mut stream, OK).await?,
            Err(why) if !life.is_over() => {
                tell(format_args!("{why}"));
                let why = why.replace(['\r', '\n'], " ");
                reply(&mut stream, &format!("{NO} {why}")).await?;
            }
            // The launch tries again.
            _ => {}
        },
        Some(Line::Hello) | None => {}
    }
    Ok(())
}

async fn reply(stream: &mut (impl AsyncWrite + Unpin), line: &str) -> io::Result<()> {
    stream.write_all(format!("{line}\n").as_bytes()).await?;
    stream.flush().await
}

/// Says so on stderr. A closed one is no reason to panic, as `eprintln` would.
pub(crate) fn tell(what: std::fmt::Arguments) {
    let _ = writeln!(io::stderr(), "{what}");
}
