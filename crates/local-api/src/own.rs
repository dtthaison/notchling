use crate::server::Shared;
use crate::still_there::peer_there;
use crate::transport::Stream;
use crate::waiting::Waiting;
use notchling_events::kinds::security::UnservedWhy;
use std::io;
use std::net::Shutdown;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub(crate) struct Own {
    stream: Arc<Stream>,
    born: Option<(u64, u64)>,
    counted: AtomicBool,
    shared: Arc<Shared>,
}

impl Own {
    pub(crate) fn new(stream: Stream, shared: Arc<Shared>) -> Own {
        Own {
            born: identity(&stream),
            stream: Arc::new(stream),
            counted: AtomicBool::new(false),
            shared,
        }
    }

    pub(crate) fn stream(&self) -> &Stream {
        &self.stream
    }

    pub(crate) fn waiting(&self) -> Waiting<'_> {
        let limits = &self.shared.limits;
        Waiting::new(&self.stream, limits.tick, limits.write_within)
    }

    pub(crate) fn is_ours(&self) -> bool {
        self.born.is_some() && identity(&self.stream) == self.born
    }

    pub(crate) fn shut(&self) {
        if self.is_ours() {
            let _ = self.stream.shutdown(Shutdown::Both);
        }
    }

    pub(crate) fn failed(&self, error: &io::Error) {
        if lost(error) {
            self.lost(error);
        } else if peer_there(&self.stream) {
            self.count(error);
        }
    }

    fn count(&self, error: &io::Error) -> bool {
        let first = !self.counted.swap(true, Ordering::SeqCst);
        if first {
            self.shared.unserved(UnservedWhy::SocketError, Some(error));
        }
        first
    }

    fn lost(&self, error: &io::Error) {
        if self.count(error) {
            self.shared
                .descriptor_lost(number(&self.stream), error, self.is_ours());
        }
    }
}

impl Drop for Own {
    fn drop(&mut self) {
        if self.is_ours() {
            return;
        }
        self.lost(&closed_behind_us());
        std::mem::forget(self.stream.clone());
    }
}

#[cfg(unix)]
pub(crate) fn lost(error: &io::Error) -> bool {
    matches!(
        error.raw_os_error(),
        Some(libc::EBADF) | Some(libc::ENOTSOCK)
    )
}

#[cfg(not(unix))]
pub(crate) fn lost(_: &io::Error) -> bool {
    false
}

#[cfg(unix)]
fn closed_behind_us() -> io::Error {
    io::Error::from_raw_os_error(libc::EBADF)
}

#[cfg(not(unix))]
fn closed_behind_us() -> io::Error {
    io::Error::from(io::ErrorKind::NotConnected)
}

#[cfg(unix)]
fn number(stream: &Stream) -> i32 {
    use std::os::fd::AsRawFd;
    stream.as_raw_fd()
}

#[cfg(not(unix))]
fn number(stream: &Stream) -> i32 {
    match *stream {}
}

#[cfg(unix)]
#[allow(clippy::unnecessary_cast)]
fn identity(stream: &Stream) -> Option<(u64, u64)> {
    let mut info: libc::stat = unsafe { std::mem::zeroed() };
    let got = unsafe { libc::fstat(number(stream), &mut info) };
    let socket = info.st_mode & libc::S_IFMT == libc::S_IFSOCK;
    (got == 0 && socket).then_some((info.st_dev as u64, info.st_ino as u64))
}

#[cfg(not(unix))]
fn identity(stream: &Stream) -> Option<(u64, u64)> {
    match *stream {}
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn two_sockets_never_read_as_the_same_one() {
        let pairs: Vec<_> = (0..20).map(|_| Stream::pair().unwrap()).collect();
        let mut known: Vec<_> = pairs
            .iter()
            .flat_map(|(a, b)| [identity(a).unwrap(), identity(b).unwrap()])
            .collect();
        assert_eq!(identity(&pairs[3].0), Some(known[6]), "it stays the same");
        let first = known[0];
        drop(pairs);
        let (next, _) = Stream::pair().unwrap();
        assert_ne!(
            identity(&next).unwrap(),
            first,
            "nor after a number is reused"
        );
        known.sort_unstable();
        known.dedup();
        assert_eq!(known.len(), 40);
    }

    #[test]
    fn only_a_number_that_is_no_socket_of_ours_reads_as_lost() {
        for code in [libc::EBADF, libc::ENOTSOCK] {
            assert!(lost(&io::Error::from_raw_os_error(code)));
        }
        for code in [libc::EPIPE, libc::EINVAL, libc::ECONNRESET, libc::EAGAIN] {
            assert!(!lost(&io::Error::from_raw_os_error(code)));
        }
    }
}
