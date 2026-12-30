//! `--mcp`: an agent's MCP over stdin and stdout. This process passes the
//! agent's calls on to the app, which it starts when none is open. Where the app
//! cannot be started, the agent has a private session in this process.

use std::io;
use std::process::ChildStderr;
use std::sync::Arc;
use std::time::Duration;

use mfw_project::Dirs;
use mfw_project::endpoint;
use mfw_service::Service;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, ClientCapabilities, ClientConfig, ErrorCode,
    ErrorData, Implementation, ListToolsResult, PaginatedRequestParams, ServerConfig,
};
use rmcp::service::{RequestContext, RunningService, ServiceError};
use rmcp::{RoleClient, RoleServer, ServerHandler, ServiceExt};
use tokio::sync::Mutex;
use tokio::time::{Instant, sleep, timeout_at};

use crate::launch::RETRY;
use crate::mcp::{self, Server};

/// How long an app may take to answer, from its start.
const PATIENCE: Duration = Duration::from_secs(10);
/// How long the calls that still run get once the agent hung up.
const FINISH: Duration = Duration::from_secs(2);

/// An agent's session: the app's, or its own.
#[derive(Clone)]
enum Session {
    App(Arc<RunningService<RoleClient, ClientConfig>>),
    Own(Arc<Server>),
}

/// The agent's server. `start` starts the app, and `private` makes a session
/// that knows why there is no app to work in.
struct Relay<S, P> {
    dirs: Dirs,
    start: S,
    private: P,
    session: Mutex<Option<Session>>,
}

/// Serves MCP over the process's stdin and stdout until the agent hangs up.
pub(crate) fn serve_stdio(
    dirs: Dirs,
    start: impl Fn() -> Result<ChildStderr, String> + Send + Sync + 'static,
    private: impl Fn(String) -> Service + Send + Sync + 'static,
) -> anyhow::Result<()> {
    let runtime = crate::runtime()?;
    let relay = Relay {
        dirs,
        start,
        private,
        session: Mutex::default(),
    };
    let stdio = (tokio::io::stdin(), tokio::io::stdout());
    let served = runtime.block_on(async {
        relay.serve(stdio).await?.waiting().await?;
        Ok(())
    });
    runtime.shutdown_timeout(FINISH);
    served
}

impl<S, P> Relay<S, P>
where
    S: Fn() -> Result<ChildStderr, String>,
    P: Fn(String) -> Service,
{
    /// The session `who` works in. An app that ended is started again.
    async fn session(&self, who: Option<Implementation>) -> Session {
        let mut session = self.session.lock().await;
        match &*session {
            Some(Session::App(app)) if app.is_transport_closed() => {}
            Some(session) => return session.clone(),
            None => {}
        }
        let who = who.unwrap_or_else(|| Implementation::new("unnamed", ""));
        let joined = self.join(who).await;
        let own = |why| Session::Own(Arc::new(Server::new((self.private)(why))));
        let joined = joined.map_or_else(own, |app| Session::App(Arc::new(app)));
        session.insert(joined).clone()
    }

    /// Joins the app as the client `who`. An error says why there is none.
    async fn join(
        &self,
        who: Implementation,
    ) -> Result<RunningService<RoleClient, ClientConfig>, String> {
        let who = ClientConfig::new(ClientCapabilities::default(), who);
        let until = Instant::now() + PATIENCE;
        let mut started = None;
        loop {
            let answered = async {
                let app = endpoint::connect(&self.dirs).await?;
                who.clone().serve(app).await.map_err(io::Error::other)
            };
            let failed = match timeout_at(until, answered).await {
                Ok(Ok(app)) => return Ok(app),
                Ok(Err(e)) => e.to_string(),
                Err(_) => "it does not answer".to_owned(),
            };
            let said = match &started {
                None => started.insert(said_by((self.start)()?)),
                Some(said) => said,
            };
            // Nothing is said by one that found another app starting or ending.
            match said.try_recv() {
                Ok(why) if !why.is_empty() => return Err(format!("the app did not start: {why}")),
                _ if Instant::now() < until => sleep(RETRY).await,
                _ => {
                    let log = mfw_service::log::file(&self.dirs);
                    let log = log.display();
                    return Err(format!("cannot join the app: {failed}. Its log is {log}"));
                }
            }
        }
    }
}

/// What an app that is starting says, once it ended. The app may write there as
/// long as the receiver lives.
fn said_by(app: ChildStderr) -> std::sync::mpsc::Receiver<String> {
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let said = io::read_to_string(app).unwrap_or_else(|e| e.to_string());
        // necro-allow rust/swallowed-error: the agent joined an app and asks no more
        let _ = tell.send(said.trim().to_owned());
    });
    told
}

impl<S, P> ServerHandler for Relay<S, P>
where
    S: Fn() -> Result<ChildStderr, String> + Send + Sync + 'static,
    P: Fn(String) -> Service + Send + Sync + 'static,
{
    fn get_info(&self) -> ServerConfig {
        mcp::info()
    }

    async fn list_tools(
        &self,
        _page: Option<PaginatedRequestParams>,
        _cx: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(mcp::tools()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        cx: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        match self.session(cx.client_info()).await {
            Session::Own(server) => server.call_tool(request, cx).await,
            Session::App(app) => match app.call_tool(request).await {
                Ok(result) => Ok(result.into()),
                Err(ServiceError::McpError(refused)) => Err(refused),
                Err(_) => {
                    let why = "Maleficium closed; retry";
                    Err(ErrorData::new(ErrorCode(-32000), why, None))
                }
            },
        }
    }
}
