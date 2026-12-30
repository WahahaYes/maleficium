//! A named pipe that this user owns and nobody else may open.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::null_mut;
use std::time::{Duration, Instant};

use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
};
use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_PIPE_BUSY, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo,
    SDDL_REVISION_1, SE_KERNEL_OBJECT,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, OWNER_SECURITY_INFORMATION, PSID, SECURITY_ATTRIBUTES, TOKEN_QUERY,
    TOKEN_USER, TokenUser,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use super::{refused, unusable};
use crate::Dirs;
use crate::dirs::path_hash;
use crate::guard::resolved;

/// How long to wait for a pipe that is busy.
const BUSY: Duration = Duration::from_millis(10);
/// How long the pipe of an app that ended may stay.
const ENDS: Duration = Duration::from_secs(2);

pub struct Listener {
    name: String,
    /// The instance the next client gets. There is always one, so the name
    /// stays ours.
    next: NamedPipeServer,
}

impl Listener {
    /// For the process that [`claim`](super::claim)ed the folder. It fails when
    /// another program has the name for longer than an app takes to end.
    pub fn new(dirs: &Dirs) -> io::Result<Self> {
        let name = pipe(dirs);
        let until = Instant::now() + ENDS;
        loop {
            match instance(&name, true) {
                Err(e) if is(&e, ERROR_ACCESS_DENIED) && Instant::now() < until => {
                    std::thread::sleep(BUSY);
                }
                Err(e) => return Err(unusable(&name, &e)),
                Ok(next) => return Ok(Self { name, next }),
            }
        }
    }

    /// The next connection. The pipe lets only this user connect.
    pub async fn accept(&mut self) -> io::Result<NamedPipeServer> {
        self.next.connect().await?;
        let next = instance(&self.name, false)?;
        Ok(std::mem::replace(&mut self.next, next))
    }
}

pub async fn connect(dirs: &Dirs) -> io::Result<NamedPipeClient> {
    let name = pipe(dirs);
    let client = loop {
        match ClientOptions::new().open(&name) {
            // The app is between two connections.
            Err(e) if is(&e, ERROR_PIPE_BUSY) => {
                tokio::time::sleep(BUSY).await;
            }
            opened => break opened?,
        }
    };
    // To make a pipe that another user owns takes an administrator.
    if owner(&client)? == user()? {
        Ok(client)
    } else {
        Err(refused())
    }
}

fn is(e: &io::Error, code: u32) -> bool {
    e.raw_os_error() == Some(code.cast_signed())
}

fn pipe(dirs: &Dirs) -> String {
    let folder = u128::from_be_bytes(path_hash(&resolved(dirs.data())));
    format!(r"\\.\pipe\maleficium-{folder:032x}")
}

/// Makes one instance of the pipe, owned by this user, who alone may open it.
/// The owner is named because an elevated process would give its objects to
/// the Administrators group.
fn instance(name: &str, first: bool) -> io::Result<NamedPipeServer> {
    let user = user()?;
    let text = format!("O:{user}D:P(A;;GA;;;{user})\0");
    let text: Vec<u16> = text.encode_utf16().collect();
    let mut descriptor = Local(null_mut());
    // SAFETY: `text` ends with a NUL, and `descriptor` frees the result.
    done(unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            text.as_ptr(),
            SDDL_REVISION_1,
            &raw mut descriptor.0,
            null_mut(),
        )
    })?;
    let mut attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: 0,
    };
    // SAFETY: `attributes` and the descriptor it points at outlive the call.
    unsafe {
        ServerOptions::new()
            .first_pipe_instance(first)
            .create_with_security_attributes_raw(name, (&raw mut attributes).cast())
    }
}

/// The SID of the pipe's owner.
fn owner(pipe: &NamedPipeClient) -> io::Result<String> {
    let mut owner: PSID = null_mut();
    let mut descriptor = Local(null_mut());
    // SAFETY: the handle is open, and `owner` points into the descriptor, which
    // lives until the end.
    unsafe {
        let failed = GetSecurityInfo(
            pipe.as_raw_handle(),
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &raw mut owner,
            null_mut(),
            null_mut(),
            null_mut(),
            &raw mut descriptor.0,
        );
        if failed != 0 {
            return Err(io::Error::from_raw_os_error(failed.cast_signed()));
        }
        text(owner)
    }
}

/// The SID of the user this process runs as.
fn user() -> io::Result<String> {
    let mut token = null_mut();
    // A TOKEN_USER (16 bytes) and the SID it points at (68 at most), aligned.
    let mut info = [0u64; 16];
    // SAFETY: the token's handle is ours to close, `info` is writable for the
    // size given, and holds a TOKEN_USER and its SID after the call.
    unsafe {
        done(OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_QUERY,
            &raw mut token,
        ))?;
        let token = OwnedHandle::from_raw_handle(token);
        done(GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            info.as_mut_ptr().cast(),
            size_of_val(&info) as u32,
            &mut 0,
        ))?;
        text((*info.as_ptr().cast::<TOKEN_USER>()).User.Sid)
    }
}

/// The `S-1-…` form of a SID.
///
/// # Safety
///
/// `sid` points at a valid SID.
unsafe fn text(sid: PSID) -> io::Result<String> {
    let mut text: *mut u16 = null_mut();
    // SAFETY: `sid` is valid, as the caller promises. The call gives a string
    // that ends with a NUL and that `_free` keeps until the end.
    unsafe {
        done(ConvertSidToStringSidW(sid, &raw mut text))?;
        let _free = Local(text.cast());
        let len = (0..).take_while(|&i| *text.add(i) != 0).count();
        let text = std::slice::from_raw_parts(text, len);
        String::from_utf16(text).map_err(io::Error::other)
    }
}

/// The error of a Win32 call that returned `done`.
fn done(done: i32) -> io::Result<()> {
    if done == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// Memory a Win32 call allocated with LocalAlloc.
struct Local(*mut core::ffi::c_void);

impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: the pointer is null, which LocalFree ignores, or ours to
        // free once.
        unsafe { LocalFree(self.0) };
    }
}
