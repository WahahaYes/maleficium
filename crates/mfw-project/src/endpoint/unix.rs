//! A socket in the data folder.

use std::io;
use std::path::PathBuf;

use tokio::net::{UnixListener, UnixStream};

use super::{refused, unusable};
use crate::Dirs;

pub struct Listener(UnixListener);

impl Listener {
    /// For the process that [`claim`](super::claim)ed the folder: a socket that
    /// is there is a dead app's.
    pub fn new(dirs: &Dirs) -> io::Result<Self> {
        let at = socket(dirs);
        let bound = match std::fs::remove_file(&at) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => UnixListener::bind(&at),
        };
        bound.map(Self).map_err(|e| unusable(at.display(), &e))
    }

    /// The next connection of this user.
    pub async fn accept(&mut self) -> io::Result<UnixStream> {
        loop {
            let (stream, _) = self.0.accept().await?;
            if is_own(&stream) {
                return Ok(stream);
            }
        }
    }
}

pub async fn connect(dirs: &Dirs) -> io::Result<UnixStream> {
    let stream = UnixStream::connect(socket(dirs)).await?;
    if is_own(&stream) {
        Ok(stream)
    } else {
        Err(refused())
    }
}

fn socket(dirs: &Dirs) -> PathBuf {
    dirs.data().join("app.sock")
}

/// Whether this user's process is known to be at the other end.
fn is_own(stream: &UnixStream) -> bool {
    // SAFETY: geteuid takes nothing and cannot fail.
    let user = unsafe { libc::geteuid() };
    stream.peer_cred().is_ok_and(|peer| peer.uid() == user)
}
