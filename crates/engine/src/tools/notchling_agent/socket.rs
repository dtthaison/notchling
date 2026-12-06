use super::lease::sock_path;
use super::live::Dial;
use crate::tools::acp::{spawned_over, Killer, Source, Spawned};
use std::io::Read;
use std::net::Shutdown;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

pub fn same_user(peer: u32, mine: u32) -> bool {
    peer == mine
}

pub fn current_uid() -> u32 {
    // SAFETY: getuid takes nothing and can't fail.
    unsafe { libc::getuid() }
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
))]
pub fn peer_uid(stream: &UnixStream) -> Option<u32> {
    let mut uid: libc::uid_t = libc::uid_t::MAX;
    let mut gid: libc::gid_t = libc::gid_t::MAX;
    // SAFETY: both out-pointers are valid for the call.
    let got = unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) };
    (got == 0 && uid != libc::uid_t::MAX).then_some(uid)
}

#[cfg(any(target_os = "linux", target_os = "android"))]
pub fn peer_uid(stream: &UnixStream) -> Option<u32> {
    let mut cred = libc::ucred {
        pid: 0,
        uid: libc::uid_t::MAX,
        gid: libc::gid_t::MAX,
    };
    let size = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let mut len = size;
    // SAFETY: `cred` and `len` are valid and `len` is `cred`'s size.
    let got = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut cred as *mut libc::ucred).cast(),
            &mut len,
        )
    };
    (got == 0 && len == size && cred.uid != libc::uid_t::MAX).then_some(cred.uid)
}

#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly",
    target_os = "linux",
    target_os = "android"
)))]
pub fn peer_uid(_stream: &UnixStream) -> Option<u32> {
    None
}

pub struct SockSource {
    stream: UnixStream,
    closer: Arc<dyn Killer>,
}

struct Closer(UnixStream);

impl Killer for Closer {
    fn kill(&self) {
        let _ = self.0.shutdown(Shutdown::Both);
    }
}

impl SockSource {
    pub fn new(stream: &UnixStream) -> std::io::Result<SockSource> {
        Ok(SockSource {
            stream: stream.try_clone()?,
            closer: Arc::new(Closer(stream.try_clone()?)),
        })
    }
}

impl Read for SockSource {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.stream.read(buf)
    }
}

impl Source for SockSource {
    fn closer(&self) -> Arc<dyn Killer> {
        self.closer.clone()
    }
}

const HELLO_WAIT: Duration = Duration::from_secs(5);
const HELLO_MAX: usize = 256;

fn hello(mut stream: &UnixStream) -> bool {
    if stream.set_read_timeout(Some(HELLO_WAIT)).is_err() {
        return false;
    }
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    while line.len() < HELLO_MAX {
        match stream.read(&mut byte) {
            Ok(1) if byte[0] == b'\n' => break,
            Ok(1) => line.push(byte[0]),
            _ => return false,
        }
    }
    let said: Option<serde_json::Value> = serde_json::from_slice(&line).ok();
    let attached = said
        .as_ref()
        .and_then(|v| v.get("method"))
        .and_then(serde_json::Value::as_str)
        == Some("_notchling/attached");
    attached && stream.set_read_timeout(None).is_ok()
}

pub fn connect(home: &Path, id: &str) -> Option<UnixStream> {
    let path = sock_path(home, id)?;
    let stream = UnixStream::connect(path).ok()?;
    if !same_user(peer_uid(&stream)?, current_uid()) {
        return None;
    }
    hello(&stream).then_some(stream)
}

pub struct SocketDial {
    home: std::path::PathBuf,
}

impl SocketDial {
    pub fn new(home: &Path) -> SocketDial {
        SocketDial {
            home: home.to_path_buf(),
        }
    }
}

impl Dial for SocketDial {
    fn dial(&self, id: &str) -> Option<Spawned> {
        let stream = connect(&self.home, id)?;
        let source = SockSource::new(&stream).ok()?;
        Some(spawned_over(source, stream))
    }
}

#[cfg(test)]
#[path = "socket_tests.rs"]
mod tests;
