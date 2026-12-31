use crate::server::Shared;
use crate::still_there::peer_there;
use crate::transport::Stream;
use notchling_events::kinds::security::UnservedWhy;
use notchling_platform::waiting::{closed_behind_us, Born, Waiting};
use std::io;
use std::net::Shutdown;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub(crate) struct Own {
    stream: Arc<Stream>,
    born: Born,
    counted: AtomicBool,
    shared: Arc<Shared>,
}

impl Own {
    pub(crate) fn new(stream: Stream, shared: Arc<Shared>) -> Own {
        Own {
            born: Born::of(&stream),
            stream: Arc::new(stream),
            counted: AtomicBool::new(false),
            shared,
        }
    }

    pub(crate) fn stream(&self) -> &Stream {
        &self.stream
    }

    pub(crate) fn waiting(&self) -> Waiting<&Stream> {
        let limits = &self.shared.limits;
        Waiting::new(self.stream(), self.born, limits.tick, limits.write_within)
    }

    pub(crate) fn is_ours(&self) -> bool {
        self.born.is_still(self.stream())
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
fn number(stream: &Stream) -> i32 {
    use std::os::fd::AsRawFd;
    stream.as_raw_fd()
}

#[cfg(not(unix))]
fn number(stream: &Stream) -> i32 {
    match *stream {}
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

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
