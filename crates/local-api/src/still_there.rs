use crate::transport::Stream;
use std::cell::Cell;
use std::marker::PhantomData;

thread_local! {
    static WATCHED: Cell<Option<i32>> = const { Cell::new(None) };
}

pub struct Watched<'a> {
    previous: Option<i32>,
    _stream: PhantomData<&'a Stream>,
}

pub fn watch(stream: &Stream) -> Watched<'_> {
    let previous = WATCHED.with(|w| w.replace(fd_of(stream)));
    Watched {
        previous,
        _stream: PhantomData,
    }
}

impl Drop for Watched<'_> {
    fn drop(&mut self) {
        let previous = self.previous.take();
        WATCHED.with(|w| w.set(previous));
    }
}

pub fn caller_still_there() -> bool {
    WATCHED.with(Cell::get).is_none_or(open)
}

pub(crate) fn peer_there(stream: &Stream) -> bool {
    fd_of(stream).is_some_and(open)
}

#[cfg(unix)]
fn fd_of(stream: &Stream) -> Option<i32> {
    use std::os::fd::AsRawFd;
    Some(stream.as_raw_fd())
}

#[cfg(not(unix))]
fn fd_of(stream: &Stream) -> Option<i32> {
    match *stream {}
}

#[cfg(unix)]
fn open(fd: i32) -> bool {
    let mut watched = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    let got = unsafe { libc::poll(&mut watched, 1, 0) };
    if got < 0 {
        return std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR);
    }
    if watched.revents & (libc::POLLERR | libc::POLLNVAL) != 0 {
        return false;
    }
    watched.revents & libc::POLLHUP == 0 || only_stopped_sending(fd)
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn only_stopped_sending(_: i32) -> bool {
    false
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "android"))))]
fn only_stopped_sending(fd: i32) -> bool {
    let mut peer: libc::sockaddr_storage = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::sockaddr_storage>() as libc::socklen_t;
    let got = unsafe { libc::getpeername(fd, std::ptr::addr_of_mut!(peer).cast(), &mut len) };
    got == 0
}

#[cfg(not(unix))]
fn open(_: i32) -> bool {
    false
}
