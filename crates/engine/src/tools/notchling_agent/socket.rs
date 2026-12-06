use super::lease::sock_path;
use super::live::{Dial, Dialed};
use crate::tools::acp::{spawned_over, Killer, Source};
use std::io::{ErrorKind, Read};
use std::net::Shutdown;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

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
const HELLO_LEAST: Duration = Duration::from_millis(1);

#[derive(Debug, PartialEq, Eq)]
enum Hello {
    Attached,
    Busy,
    Unknown,
}

fn greeted(mut next: impl FnMut(Duration) -> std::io::Result<Option<u8>>, wait: Duration) -> Hello {
    let until = Instant::now() + wait;
    let mut line = Vec::new();
    while line.len() < HELLO_MAX {
        let left = until.saturating_duration_since(Instant::now());
        if left < HELLO_LEAST {
            return Hello::Unknown;
        }
        match next(left) {
            Ok(Some(b'\n')) => {
                let said: Option<serde_json::Value> = serde_json::from_slice(&line).ok();
                let method = said.as_ref().and_then(|v| v.get("method"));
                return match method.and_then(serde_json::Value::as_str) {
                    Some("_notchling/attached") => Hello::Attached,
                    Some("_notchling/busy") => Hello::Busy,
                    _ => Hello::Unknown,
                };
            }
            Ok(Some(byte)) => line.push(byte),
            Ok(None) => return Hello::Unknown,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => return Hello::Unknown,
        }
    }
    Hello::Unknown
}

fn read_byte(mut stream: &UnixStream, left: Duration) -> std::io::Result<Option<u8>> {
    match stream.set_read_timeout(Some(left)) {
        Err(e) if e.kind() != ErrorKind::InvalidInput => return Err(e),
        _ => {}
    }
    let mut byte = [0u8; 1];
    Ok(match stream.read(&mut byte)? {
        0 => None,
        _ => Some(byte[0]),
    })
}

fn hello(stream: &UnixStream) -> Hello {
    match greeted(|left| read_byte(stream, left), HELLO_WAIT) {
        Hello::Attached if stream.set_read_timeout(None).is_err() => Hello::Unknown,
        said => said,
    }
}

pub enum Reach {
    Attached(UnixStream),
    Busy,
    Absent,
}

pub fn reach(home: &Path, id: &str) -> Reach {
    let Some(path) = sock_path(home, id) else {
        return Reach::Absent;
    };
    let Ok(stream) = UnixStream::connect(path) else {
        return Reach::Absent;
    };
    if !peer_uid(&stream).is_some_and(|peer| same_user(peer, current_uid())) {
        return Reach::Absent;
    }
    match hello(&stream) {
        Hello::Attached => Reach::Attached(stream),
        Hello::Busy => Reach::Busy,
        Hello::Unknown => Reach::Absent,
    }
}

pub fn connect(home: &Path, id: &str) -> Option<UnixStream> {
    match reach(home, id) {
        Reach::Attached(stream) => Some(stream),
        Reach::Busy | Reach::Absent => None,
    }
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
    fn dial(&self, id: &str) -> Dialed {
        let stream = match reach(&self.home, id) {
            Reach::Attached(stream) => stream,
            Reach::Busy => return Dialed::Busy,
            Reach::Absent => return Dialed::Absent,
        };
        match SockSource::new(&stream) {
            Ok(source) => Dialed::Attached(spawned_over(source, stream)),
            Err(_) => Dialed::Absent,
        }
    }
}

#[cfg(test)]
#[path = "socket_tests.rs"]
mod tests;
