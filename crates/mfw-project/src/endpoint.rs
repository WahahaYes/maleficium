//! How the processes of one user find the app that is open on a data folder. A
//! lock file in the folder says which process is the app, and is free once that
//! process ends. The app listens on a socket beside it, on Windows on a named
//! pipe. Each end refuses another user at the other.

use std::fs::{File, TryLockError};
use std::io::{self, Cursor};

use tokio::io::{
    AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, BufReader, Chain, Join, ReadHalf,
    WriteHalf,
};

use crate::Dirs;

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as sys;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as sys;

pub use sys::{Listener, connect};

/// Either end of a connection.
pub type Stream = Box<dyn Duplex>;

/// How many bytes the first line may have.
const LONGEST_LINE: u64 = 1024 * 1024;

/// What a [`Stream`] can do.
pub trait Duplex: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Duplex for T {}

/// A stream whose first line is read again before the rest.
pub type Prefixed<S> = Join<Chain<Cursor<Vec<u8>>, BufReader<ReadHalf<S>>>, WriteHalf<S>>;

/// Makes this process the app of the data folder, which is made when it is
/// missing, for as long as the file is open. None when another process is.
pub fn claim(dirs: &Dirs) -> io::Result<Option<File>> {
    dirs.make_data().map_err(io::Error::other)?;
    let at = dirs.data().join("app.lock");
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&at)
        .map_err(|e| unusable(at.display(), &e))?;
    match lock.try_lock() {
        Ok(()) => Ok(Some(lock)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(unusable(at.display(), &e)),
    }
}

/// Reads up to the first `\n`, and gives the line without it and a stream
/// that starts over at the line's first byte. A stream that ends before a
/// `\n`, or has none in its first [`LONGEST_LINE`] bytes, is an error.
///
/// The line may take any time. So the caller sets a deadline, and does not
/// await this in its accept loop.
pub async fn read_first_line(stream: Stream) -> io::Result<(String, Prefixed<Stream>)> {
    let (read, write) = tokio::io::split(stream);
    let mut read = BufReader::new(read);
    let mut line = Vec::new();
    (&mut read)
        .take(LONGEST_LINE)
        .read_until(b'\n', &mut line)
        .await?;
    let Some(text) = line.strip_suffix(b"\n") else {
        return Err(io::ErrorKind::UnexpectedEof.into());
    };
    let text = String::from_utf8(text.to_vec())
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    Ok((text, tokio::io::join(Cursor::new(line).chain(read), write)))
}

/// `e`, with the `place` that the app needs and cannot use.
fn unusable(place: impl std::fmt::Display, e: &io::Error) -> io::Error {
    let why = format!("cannot use {place}: {e}. MFW_DATA_DIR names another data folder");
    io::Error::new(e.kind(), why)
}

fn refused() -> io::Error {
    let why = "another user's program answers for this data folder";
    io::Error::new(io::ErrorKind::PermissionDenied, why)
}
