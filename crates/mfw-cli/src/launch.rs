//! A launch of the app: it shows the window that is open on its data dir, or
//! becomes the host.

use std::io;
use std::time::Duration;

use mfw_project::Dirs;
use mfw_project::endpoint::{self, Bound, Endpoint};
use tokio::io::AsyncWriteExt;

use crate::host::{HELLO, Hello, Host, LONGEST_LINE, OK, SHOW, Show};

/// How long a launch, or an agent, waits for an app that holds the endpoint to
/// answer.
pub(crate) const PATIENCE: Duration = Duration::from_secs(10);
/// How long it waits between two tries.
const RETRY: Duration = Duration::from_millis(50);

/// How a launch goes on.
pub enum HandOff {
    /// The open app showed its window.
    Shown,
    /// No app is open, and this process is the host now.
    BecomeHost(Host),
}

/// Has the app that is open on `dirs` show its window, or becomes the host
/// when there is none. An app that holds the endpoint without answering may be
/// starting or closing, so both are tried again for as long as `patience`.
///
/// Writes nothing to the data dir.
pub fn hand_off(dirs: &Dirs, patience: Duration) -> io::Result<HandOff> {
    let endpoint = endpoint::path(dirs)?;
    let runtime = crate::runtime()?;
    let tries = async {
        loop {
            if show(&endpoint).await.is_ok() {
                return Ok(None);
            }
            let bound = endpoint::bind(&endpoint).await.map_err(|e| {
                io::Error::new(e.kind(), format!("cannot listen on {endpoint}: {e}"))
            })?;
            if let Bound::Host(listener) = bound {
                return Ok(Some(listener));
            }
            tokio::time::sleep(RETRY).await;
        }
    };
    let found = runtime.block_on(async { tokio::time::timeout(patience, tries).await });
    let found: io::Result<_> = found.unwrap_or_else(|_| {
        let why = "Maleficium is already open on this data folder and does not answer";
        Err(io::Error::new(io::ErrorKind::TimedOut, why))
    });
    Ok(match found? {
        Some(listener) => HandOff::BecomeHost(Host::new(runtime, listener)),
        None => HandOff::Shown,
    })
}

/// Who the host is.
pub(crate) async fn hello(endpoint: &Endpoint) -> io::Result<Hello> {
    Ok(serde_json::from_str(&ask(endpoint, HELLO).await?)?)
}

/// Has the host show its window.
async fn show(endpoint: &Endpoint) -> io::Result<()> {
    hello(endpoint).await?;
    let line = format!("{SHOW} {}", serde_json::to_string(&Show { token: None })?);
    match ask(endpoint, &line).await?.as_str() {
        OK => Ok(()),
        _ => Err(io::ErrorKind::InvalidData.into()),
    }
}

/// The host's reply to a control line, on a connection of its own.
async fn ask(endpoint: &Endpoint, line: &str) -> io::Result<String> {
    let mut stream = endpoint::connect(endpoint).await?;
    stream.write_all(format!("{line}\n").as_bytes()).await?;
    stream.flush().await?;
    Ok(endpoint::read_first_line(stream, LONGEST_LINE).await?.0)
}
