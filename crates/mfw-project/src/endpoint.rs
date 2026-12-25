//! The local socket or named pipe an open app listens on, one per data dir.
//! Only processes of the same OS user reach each other through it: the host
//! refuses a client of another user, and a client refuses a server of
//! another user at the name it expects.

use std::io::{self, Cursor};

use tokio::io::{
    AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, BufReader, Chain, Join, ReadHalf,
    WriteHalf,
};

use crate::Dirs;
use crate::dirs::path_hash;

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as sys;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as sys;

/// Where the app of one data dir listens. It displays as the socket's path or
/// the pipe's name.
pub use sys::Endpoint;
/// The host's end. Dropping it frees the endpoint for the next [`bind`]; on
/// Windows the streams it accepted must be dropped too.
pub use sys::Listener;

/// What [`bind`] found.
pub enum Bound {
    /// This process is the host.
    Host(Listener),
    /// Another process is the host, or is becoming it. [`connect`] tells
    /// whether it is this user's.
    Taken,
}

/// Either end of a connection.
pub type Stream = Box<dyn Duplex>;

/// What a [`Stream`] can do.
pub trait Duplex: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Duplex for T {}

/// A stream whose first line is read again before the rest.
pub type Prefixed<S> = Join<Chain<Cursor<Vec<u8>>, BufReader<ReadHalf<S>>>, WriteHalf<S>>;

/// The endpoint of the data dir, which need not exist yet.
pub fn path(dirs: &Dirs) -> io::Result<Endpoint> {
    Endpoint::new(&key(path_hash(dirs.data())))
}

/// Takes the endpoint, or finds it taken. Fails when what is there is seen
/// to belong to another user. Runs in a tokio runtime with I/O and time enabled, as
/// [`connect`] does.
pub async fn bind(endpoint: &Endpoint) -> io::Result<Bound> {
    sys::bind(endpoint).await
}

/// Connects to the host. Fails when there is none, or when the server belongs
/// to another user.
pub async fn connect(endpoint: &Endpoint) -> io::Result<Stream> {
    sys::connect(endpoint).await
}

/// Reads up to the first `\n`, and gives the line without it and a stream
/// that starts over at the line's first byte. A stream that ends before a
/// `\n`, or has none in its first `longest` bytes, is an error.
///
/// The line may take any time. So the caller sets a deadline, and does not
/// await this in its accept loop.
pub async fn read_first_line(
    stream: Stream,
    longest: u64,
) -> io::Result<(String, Prefixed<Stream>)> {
    let (read, write) = tokio::io::split(stream);
    let mut read = BufReader::new(read);
    let mut line = Vec::new();
    (&mut read)
        .take(longest)
        .read_until(b'\n', &mut line)
        .await?;
    let Some(text) = line.strip_suffix(b"\n") else {
        return Err(io::ErrorKind::UnexpectedEof.into());
    };
    let text = String::from_utf8(text.to_vec())
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    Ok((text, tokio::io::join(Cursor::new(line).chain(read), write)))
}

/// The first 8 bytes of a hash, as 16 hex characters.
fn key(hash: [u8; 16]) -> String {
    hash[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// The pipe of the user with this SID for the data dir with this key.
#[cfg(any(windows, test))]
fn pipe_name(sid: &str, key: &str) -> String {
    let user = self::key(path_hash(sid.as_ref()));
    format!(r"\\.\pipe\maleficium-{user}-{key}")
}

fn refused(what: impl std::fmt::Display) -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!("{what} belongs to another user"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pipe_name_holds_the_hash_of_the_user_and_the_key() {
        assert_eq!(
            pipe_name("S-1-5-18", "0123456789abcdef"),
            r"\\.\pipe\maleficium-593347bdfcc9bfa7-0123456789abcdef"
        );
    }
}
