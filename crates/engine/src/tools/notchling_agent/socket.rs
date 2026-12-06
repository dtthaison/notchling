use super::lease::sock_path;
use super::live::Dial;
use crate::tools::acp::{spawned_over, Killer, Source, Spawned};
use std::io::Read;
use std::net::Shutdown;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::Arc;

pub fn same_user(peer: u32, mine: u32) -> bool {
    peer == mine
}

pub fn current_uid() -> u32 {
    // SAFETY: getuid takes nothing and can't fail.
    unsafe { libc::getuid() }
}

#[cfg(target_os = "macos")]
pub fn peer_uid(stream: &UnixStream) -> Option<u32> {
    let mut uid: libc::uid_t = 0;
    let mut gid: libc::gid_t = 0;
    // SAFETY: both out-pointers are valid for the call.
    let got = unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) };
    (got == 0).then_some(uid)
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn peer_uid(stream: &UnixStream) -> Option<u32> {
    let mut cred = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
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
    (got == 0).then_some(cred.uid)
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

pub fn connect(home: &Path, id: &str) -> Option<UnixStream> {
    let path = sock_path(home, id)?;
    let stream = UnixStream::connect(path).ok()?;
    same_user(peer_uid(&stream)?, current_uid()).then_some(stream)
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
