//! A named pipe that this user owns and nobody else may open.

use std::fmt;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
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

use super::{Bound, Stream, pipe_name, refused};

/// How long a pipe may have no instance free: its host is between two
/// connections, or closing.
const BUSY: Duration = Duration::from_secs(2);
const RETRY: Duration = Duration::from_millis(50);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pipe: String,
    /// This user's SID, as text.
    user: String,
}

impl Endpoint {
    pub(super) fn new(key: &str) -> io::Result<Self> {
        let user = user_sid()?;
        Ok(Self {
            pipe: pipe_name(&user, key),
            user,
        })
    }
}

impl fmt::Display for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.pipe)
    }
}

pub struct Listener {
    endpoint: Endpoint,
    /// The instance the next client gets. There is always one, so the name
    /// stays ours.
    spare: NamedPipeServer,
}

impl Listener {
    /// The next connection. The pipe lets only this user connect.
    pub async fn accept(&mut self) -> io::Result<Stream> {
        self.spare.connect().await?;
        let next = instance(&self.endpoint, false)?;
        Ok(Box::new(std::mem::replace(&mut self.spare, next)))
    }

    /// Nothing cleans up pipes, so there is nothing to mark.
    pub fn touch(&self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for Listener {
    /// The runtime closes the handle a moment later. Until then a client
    /// could still connect, to nobody.
    fn drop(&mut self) {
        // It fails only for a pipe that is closed already
        let _ = self.spare.disconnect();
    }
}

pub async fn bind(endpoint: &Endpoint) -> io::Result<Bound> {
    let until = Instant::now() + BUSY;
    loop {
        match instance(endpoint, true) {
            Err(e) if is(&e, ERROR_ACCESS_DENIED) => {}
            made => {
                return made.map(|spare| {
                    Bound::Host(Listener {
                        endpoint: endpoint.clone(),
                        spare,
                    })
                });
            }
        }
        match open(endpoint).await {
            Ok(_) => return Ok(Bound::Taken),
            // Its host left in between.
            Err(e) if e.kind() == io::ErrorKind::NotFound && Instant::now() < until => {
                tokio::time::sleep(RETRY).await;
            }
            // Its host has yet to accept a client. Whose pipe it is stays
            // unchecked, which is safe: nothing was sent to it, and `connect`
            // checks the owner before it gives out a stream.
            Err(e) if is(&e, ERROR_PIPE_BUSY) => return Ok(Bound::Taken),
            Err(e) => return Err(e),
        }
    }
}

pub async fn connect(endpoint: &Endpoint) -> io::Result<Stream> {
    Ok(Box::new(open(endpoint).await?))
}

/// Opens the pipe as a client, and refuses one of another user.
async fn open(endpoint: &Endpoint) -> io::Result<NamedPipeClient> {
    let until = Instant::now() + BUSY;
    loop {
        match ClientOptions::new().open(&endpoint.pipe) {
            Err(e) if is(&e, ERROR_PIPE_BUSY) && Instant::now() < until => {
                tokio::time::sleep(RETRY).await;
            }
            opened => {
                let pipe = opened?;
                check_owner(&pipe, &endpoint.user)?;
                return Ok(pipe);
            }
        }
    }
}

fn is(e: &io::Error, code: u32) -> bool {
    e.raw_os_error() == Some(code.cast_signed())
}

/// Makes one instance of the pipe, owned by this user, who alone may open it.
/// The owner is named because an elevated process would give its objects to
/// the Administrators group.
fn instance(endpoint: &Endpoint, first: bool) -> io::Result<NamedPipeServer> {
    let user = &endpoint.user;
    let text = wide(&format!("O:{user}D:P(A;;GA;;;{user})"));
    let mut descriptor = Local(std::ptr::null_mut());
    // SAFETY: `text` is NUL-terminated, and `descriptor` takes the result,
    // which it frees.
    let made = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            text.as_ptr(),
            SDDL_REVISION_1,
            &raw mut descriptor.0,
            std::ptr::null_mut(),
        )
    };
    if made == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: 0,
    };
    // SAFETY: `attributes` and the descriptor it points at outlive the call.
    unsafe {
        ServerOptions::new()
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .create_with_security_attributes_raw(&endpoint.pipe, (&raw mut attributes).cast())
    }
}

/// Refuses a pipe that is not owned by `user`. No other user can make one
/// that is: that takes a privilege only administrators have.
fn check_owner(pipe: &impl AsRawHandle, user: &str) -> io::Result<()> {
    let mut owner: PSID = std::ptr::null_mut();
    let mut descriptor = Local(std::ptr::null_mut());
    // SAFETY: the handle is open for the call; `owner` will point into the
    // descriptor, which `descriptor` frees.
    let failed = unsafe {
        GetSecurityInfo(
            pipe.as_raw_handle(),
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &raw mut owner,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &raw mut descriptor.0,
        )
    };
    if failed != 0 {
        return Err(io::Error::from_raw_os_error(failed.cast_signed()));
    }
    // SAFETY: `owner` points at a SID in `descriptor`, which is still alive.
    if unsafe { sid_text(owner) }? == user {
        Ok(())
    } else {
        Err(refused("the server of the pipe"))
    }
}

/// The SID of the user this process runs as.
fn user_sid() -> io::Result<String> {
    let mut token = std::ptr::null_mut();
    // SAFETY: the current process's handle needs no closing; `token` takes
    // the new handle.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call above made this handle, and nothing else closes it.
    let token = unsafe { OwnedHandle::from_raw_handle(token) };
    // A TOKEN_USER (16 bytes) and the SID it points at (68 at most), aligned.
    let mut info = [0u64; 16];
    let mut len = 0;
    // SAFETY: `info` is writable for the size given.
    let read = unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            info.as_mut_ptr().cast(),
            size_of_val(&info) as u32,
            &raw mut len,
        )
    };
    if read == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call above filled `info` with a TOKEN_USER, whose SID lies
    // in `info` too.
    unsafe { sid_text((*info.as_ptr().cast::<TOKEN_USER>()).User.Sid) }
}

/// The `S-1-…` form of a SID.
///
/// # Safety
///
/// `sid` points at a valid SID.
unsafe fn sid_text(sid: PSID) -> io::Result<String> {
    let mut text: *mut u16 = std::ptr::null_mut();
    // SAFETY: `sid` is valid, as the caller promises.
    if unsafe { ConvertSidToStringSidW(sid, &raw mut text) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let _free = Local(text.cast());
    // SAFETY: the call above gave a NUL-terminated string, which `_free`
    // keeps until the end.
    let units = unsafe {
        let len = (0..).take_while(|&i| *text.add(i) != 0).count();
        std::slice::from_raw_parts(text, len)
    };
    String::from_utf16(units).map_err(io::Error::other)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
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

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Security::{
        ACCESS_ALLOWED_ACE, ACL, DACL_SECURITY_INFORMATION, GetAce, GetSecurityDescriptorControl,
        SE_DACL_PROTECTED,
    };

    /// Who the pipe's protected DACL allows in.
    fn allowed(pipe: &NamedPipeServer) -> Vec<String> {
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let mut descriptor = Local(std::ptr::null_mut());
        // SAFETY: the handle is open; `dacl` points into `descriptor`, which
        // outlives every use of it here.
        unsafe {
            let failed = GetSecurityInfo(
                pipe.as_raw_handle(),
                SE_KERNEL_OBJECT,
                DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &raw mut dacl,
                std::ptr::null_mut(),
                &raw mut descriptor.0,
            );
            assert_eq!(failed, 0);
            let (mut control, mut revision) = (0, 0);
            assert_ne!(
                GetSecurityDescriptorControl(descriptor.0, &raw mut control, &raw mut revision),
                0
            );
            assert_ne!(control & SE_DACL_PROTECTED, 0);
            (0..u32::from((*dacl).AceCount))
                .map(|i| {
                    let mut ace = std::ptr::null_mut();
                    assert_ne!(GetAce(dacl, i, &raw mut ace), 0);
                    let ace = ace.cast::<ACCESS_ALLOWED_ACE>();
                    assert_eq!((*ace).Header.AceType, 0, "an allow entry");
                    sid_text((&raw mut (*ace).SidStart).cast()).unwrap()
                })
                .collect()
        }
    }

    #[tokio::test]
    async fn every_instance_is_this_users_alone() {
        let key = format!("test-{}", std::process::id());
        let endpoint = Endpoint::new(&key).unwrap();
        let first = instance(&endpoint, true).unwrap();
        let second = instance(&endpoint, false).unwrap();
        for pipe in [&first, &second] {
            assert_eq!(allowed(pipe), [endpoint.user.as_str()]);
            assert!(check_owner(pipe, &endpoint.user).is_ok());
            assert!(check_owner(pipe, "S-1-5-18").is_err());
        }
        // A client that expects another owner does not talk to it.
        let other = Endpoint {
            user: "S-1-5-18".into(),
            ..endpoint
        };
        assert!(connect(&other).await.is_err());
    }
}
