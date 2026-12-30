//! The open app's end of the socket. A connection is an agent's `--mcp`, which
//! speaks MCP, or another launch, which sends [`SHOW`] and gets one line back.

use std::fs::File;
use std::sync::Arc;
use std::time::{Duration, Instant};

use mfw_project::endpoint::Listener;
use mfw_service::Service;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::runtime::Runtime;
use tokio::time::sleep;

use crate::mcp;

/// Asks for the window. The desktop's permission to take the focus follows it.
/// [`OK`] comes back once the window shows, else why it cannot. An app that ends
/// sends nothing.
pub(crate) const SHOW: &str = "SHOW ";
pub(crate) const OK: &str = "OK";

/// How long the app runs without a window or an agent.
const UNUSED: Duration = Duration::from_secs(10);
/// How often it looks whether it is used, or was updated.
const LOOK: Duration = Duration::from_secs(1);
/// How long the agents' calls get to finish what they write.
const FINISH: Duration = Duration::from_secs(2);

/// Has the window shown, opening it when there is none, and says whether it is:
/// not when it is about to close. An error says why it cannot open.
type Show = Arc<dyn Fn(String) -> Result<bool, String> + Send + Sync>;

/// This process as the app of its data folder.
pub struct Host {
    pub(crate) runtime: Runtime,
    pub(crate) listener: Option<Listener>,
    pub(crate) claim: File,
}

impl Host {
    /// Lets agents and other launches in. `over` is called when nobody uses the
    /// app, or an update takes its place, and has to lead to [`Host::quit`].
    pub fn serve(
        &mut self,
        service: Service,
        show: impl Fn(String) -> Result<bool, String> + Send + Sync + 'static,
        over: impl Fn() + Send + 'static,
    ) {
        let Some(mut listener) = self.listener.take() else {
            return;
        };
        let (show, session): (Show, _) = (Arc::new(show), service.clone());
        self.runtime.spawn(async move {
            loop {
                match listener.accept().await {
                    Ok(stream) => {
                        tokio::spawn(answer(stream, session.clone(), show.clone()));
                    }
                    // Such as too many open files, which would come back at once.
                    Err(_) => sleep(LOOK).await,
                }
            }
        });
        self.runtime.spawn(async move {
            let mut used = Instant::now();
            // An agent's next call starts the version that is installed.
            while used.elapsed() < UNUSED && !service.gives_way() {
                sleep(LOOK).await;
                if service.is_used() {
                    used = Instant::now();
                }
            }
            over();
        });
    }

    /// Ends the session: its jobs stop, and the agents are cut off once what
    /// they write is written. The data folder stays claimed until the process
    /// ends: a call that takes longer still holds its connection.
    pub fn quit(self, service: &Service) {
        service.shutdown();
        self.runtime.shutdown_timeout(FINISH);
        std::mem::forget(self.claim);
    }
}

/// Serves one connection until it ends.
async fn answer(
    stream: impl AsyncRead + AsyncWrite + Send + Unpin + 'static,
    service: Service,
    show: Show,
) -> anyhow::Result<()> {
    let mut stream = BufReader::new(stream);
    if stream.fill_buf().await?.starts_with(b"{") {
        return mcp::serve(stream, service).await;
    }
    let mut line = String::new();
    stream.read_line(&mut line).await?;
    if let Some(token) = line.strip_prefix(SHOW) {
        let token = token.trim_end().to_owned();
        let said = match tokio::task::spawn_blocking(move || show(token)).await? {
            Ok(true) => OK.to_owned(),
            Ok(false) => return Ok(()),
            Err(why) => why,
        };
        stream.write_all(format!("{said}\n").as_bytes()).await?;
        stream.flush().await?;
    }
    Ok(())
}
