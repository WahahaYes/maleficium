//! How the processes of one user find the app that is open on a data folder. A
//! lock file in the folder says which process is the app, and is free once that
//! process ends. The app listens on a socket beside it, on Windows on a named
//! pipe. Each end refuses another user at the other.

use std::fs::{File, TryLockError};
use std::io;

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

/// `e`, with the `place` that the app needs and cannot use.
fn unusable(place: impl std::fmt::Display, e: &io::Error) -> io::Error {
    let why = format!("cannot use {place}: {e}. MFW_DATA_DIR names another data folder");
    io::Error::new(e.kind(), why)
}

fn refused() -> io::Error {
    let why = "another user's program answers for this data folder";
    io::Error::new(io::ErrorKind::PermissionDenied, why)
}
