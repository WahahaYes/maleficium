//! A socket in a folder only this user can enter, beside a lock file the
//! host holds for life.

use std::ffi::CString;
use std::fmt;
use std::fs::{DirBuilder, File, OpenOptions, TryLockError};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::net::{UnixListener, UnixStream};

use super::{Bound, Stream, refused};

/// How often to try the folder's lock. A cleaner holds it briefly.
const DIR_LOCK_TRIES: u32 = 10;
const DIR_LOCK_RETRY: Duration = Duration::from_millis(20);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    dir: PathBuf,
    name: String,
}

impl Endpoint {
    #[cfg(not(target_os = "macos"))]
    pub(super) fn new(key: &str) -> io::Result<Self> {
        Ok(Self {
            dir: format!("/tmp/maleficium-{}", uid()).into(),
            name: key.to_owned(),
        })
    }

    /// The user's own temp folder, which `$TMPDIR` does not name in every
    /// session.
    #[cfg(target_os = "macos")]
    pub(super) fn new(key: &str) -> io::Result<Self> {
        let mut buf = [0u8; libc::PATH_MAX as usize];
        // SAFETY: confstr writes at most `buf.len()` bytes into `buf`.
        let len = unsafe {
            libc::confstr(
                libc::_CS_DARWIN_USER_TEMP_DIR,
                buf.as_mut_ptr().cast(),
                buf.len(),
            )
        };
        // The length counts the closing NUL; 0 is a failure.
        let Some(dir) = len.checked_sub(1).and_then(|end| buf.get(..end)) else {
            return Err(io::Error::other("macOS names no temp folder for this user"));
        };
        // Without the trailing slash, which would follow a link.
        let dir = Path::new(std::ffi::OsStr::from_bytes(dir));
        Ok(Self {
            dir: dir.components().collect(),
            name: format!("mfw-{key}"),
        })
    }

    fn socket(&self) -> PathBuf {
        self.dir.join(format!("{}.sock", self.name))
    }

    fn lock(&self) -> PathBuf {
        self.dir.join(format!("{}.lock", self.name))
    }
}

impl fmt::Display for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.socket().display().fmt(f)
    }
}

pub struct Listener {
    inner: UnixListener,
    endpoint: Endpoint,
    /// Exclusive: whoever holds it is the host.
    lock: File,
    /// Locked too, shared, unless another program had it: systemd-tmpfiles
    /// leaves a locked folder alone.
    _dir: File,
}

impl Listener {
    /// The next connection from this user. One from another user is dropped.
    pub async fn accept(&mut self) -> io::Result<Stream> {
        loop {
            let (stream, _) = self.inner.accept().await?;
            if check_peer(&stream, uid()).is_ok() {
                return Ok(Box::new(stream));
            }
        }
    }

    /// Marks the socket and the lock as in use, for cleaners that delete old
    /// temp files. Fails when they are gone or another host's.
    pub fn touch(&self) -> io::Result<()> {
        if !in_place(&self.lock, &self.endpoint.lock())? {
            return Err(io::ErrorKind::NotFound.into());
        }
        touch(&self.endpoint.lock())?;
        touch(&self.endpoint.socket())
    }
}

impl Drop for Listener {
    /// Unlinks the socket while the lock is still held. When the lock file was
    /// deleted, the socket may be another host's, and stays. The lock file
    /// stays too: unlinking it would let two processes lock two files of one
    /// name.
    fn drop(&mut self) {
        if in_place(&self.lock, &self.endpoint.lock()).unwrap_or(false) {
            // necro-allow rust/swallowed-error: a socket left behind is stale, and the next host replaces it
            let _ = std::fs::remove_file(self.endpoint.socket());
        }
    }
}

pub async fn bind(endpoint: &Endpoint) -> io::Result<Bound> {
    let (dir, lock) = loop {
        match DirBuilder::new().mode(0o700).create(&endpoint.dir) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
        match hold(endpoint).await {
            Ok(Some(held)) => break held,
            Ok(None) => return Ok(Bound::Taken),
            // A cleaner deleted the folder or the lock file meanwhile.
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    };
    // The lock is ours, so a socket here is a dead host's.
    match std::fs::remove_file(endpoint.socket()) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let listener = Listener {
        inner: UnixListener::bind(endpoint.socket())?,
        endpoint: endpoint.clone(),
        lock,
        _dir: dir,
    };
    // The lock file may be an old one.
    listener.touch()?;
    Ok(Bound::Host(listener))
}

/// Opens the folder and locks the lock file in it: none when another process
/// has it, `NotFound` when either was deleted before its lock.
async fn hold(endpoint: &Endpoint) -> io::Result<Option<(File, File)>> {
    let dir = open_dir(&endpoint.dir, uid())?;
    // The lock only keeps a cleaner away, so the app hosts without it when
    // another program keeps the folder locked.
    for _ in 0..DIR_LOCK_TRIES {
        if dir.try_lock_shared().is_ok() {
            break;
        }
        tokio::time::sleep(DIR_LOCK_RETRY).await;
    }
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(endpoint.lock())?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Ok(None),
        Err(TryLockError::Error(e)) => return Err(e),
    }
    // A lock on a deleted file keeps nobody out.
    if in_place(&dir, &endpoint.dir)? && in_place(&lock, &endpoint.lock())? {
        Ok(Some((dir, lock)))
    } else {
        Err(io::ErrorKind::NotFound.into())
    }
}

pub async fn connect(endpoint: &Endpoint) -> io::Result<Stream> {
    open_dir(&endpoint.dir, uid())?;
    let stream = UnixStream::connect(endpoint.socket()).await?;
    check_peer(&stream, uid())?;
    Ok(Box::new(stream))
}

fn uid() -> libc::uid_t {
    // SAFETY: geteuid takes nothing and cannot fail.
    unsafe { libc::geteuid() }
}

/// Opens the folder at `dir`, which must be a real folder that only the user
/// `uid` can enter.
fn open_dir(dir: &Path, uid: libc::uid_t) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(dir)
        .map_err(|e| io::Error::new(e.kind(), format!("cannot open {}: {e}", dir.display())))?;
    let meta = file.metadata()?;
    if meta.uid() != uid {
        return Err(refused(dir.display()));
    }
    if meta.mode() & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "{} is open to other users: its mode must be 700",
                dir.display()
            ),
        ));
    }
    Ok(file)
}

/// Whether `path` still names the open `file`.
fn in_place(file: &File, path: &Path) -> io::Result<bool> {
    let open = file.metadata()?;
    match std::fs::symlink_metadata(path) {
        Ok(now) => Ok((now.dev(), now.ino()) == (open.dev(), open.ino())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// Refuses a peer that is not the user `uid`. For a client the peer is the
/// process that made the socket listen.
fn check_peer(stream: &UnixStream, uid: libc::uid_t) -> io::Result<()> {
    if stream.peer_cred()?.uid() == uid {
        Ok(())
    } else {
        Err(refused("the other end of the socket"))
    }
}

/// Sets the file's times to now. A socket cannot be opened for it.
fn touch(path: &Path) -> io::Result<()> {
    let path = CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: `path` is a NUL-terminated string that outlives the call, and
    // null times mean now.
    let done = unsafe {
        libc::utimensat(
            libc::AT_FDCWD,
            path.as_ptr(),
            std::ptr::null(),
            libc::AT_SYMLINK_NOFOLLOW,
        )
    };
    if done == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[tokio::test]
    async fn a_folder_others_could_enter_or_own_is_refused() {
        let root = crate::test_scratch::dir("ep");
        std::fs::create_dir_all(&root).unwrap();
        // Short names: a socket path on macOS holds 103 bytes, and its temp
        // folder takes half.
        let at = |dir: &str| Endpoint {
            dir: root.join(dir),
            name: dir.into(),
        };
        let private = at("ok");
        assert!(matches!(bind(&private).await, Ok(Bound::Host(_))));
        // Another program's lock on the folder does not keep the app out.
        let locked = File::open(&private.dir).unwrap();
        locked.lock().unwrap();
        assert!(matches!(bind(&private).await, Ok(Bound::Host(_))));
        assert!(open_dir(&private.dir, uid()).is_ok());
        assert!(open_dir(&private.dir, uid() + 1).is_err());

        let open = at("open");
        std::fs::create_dir(&open.dir).unwrap();
        std::fs::set_permissions(&open.dir, PermissionsExt::from_mode(0o755)).unwrap();
        let link = at("link");
        symlink(&private.dir, &link.dir).unwrap();
        for refused in [open, link] {
            assert!(bind(&refused).await.is_err(), "{refused}");
            assert!(!refused.lock().exists(), "{refused}");
            // A server is there, so only the folder can be the reason.
            let _server = std::os::unix::net::UnixListener::bind(refused.socket()).unwrap();
            assert!(connect(&refused).await.is_err(), "{refused}");
        }
    }

    #[tokio::test]
    async fn a_peer_of_another_user_is_refused() {
        let (ours, _other) = UnixStream::pair().unwrap();
        assert!(check_peer(&ours, uid()).is_ok());
        assert!(check_peer(&ours, uid() + 1).is_err());
    }
}
