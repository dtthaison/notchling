use crate::transport::Stream;
use std::cell::Cell;

thread_local! {
    static WATCHED: Cell<Option<i32>> = const { Cell::new(None) };
}

pub struct Watched {
    previous: Option<i32>,
}

pub fn watch(stream: &Stream) -> Watched {
    let previous = WATCHED.with(|w| w.replace(fd_of(stream)));
    Watched { previous }
}

impl Drop for Watched {
    fn drop(&mut self) {
        let previous = self.previous.take();
        WATCHED.with(|w| w.set(previous));
    }
}

pub fn caller_still_there() -> bool {
    WATCHED.with(Cell::get).is_none_or(open)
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
    let mut byte = 0u8;
    let got = unsafe {
        libc::recv(
            fd,
            std::ptr::addr_of_mut!(byte).cast(),
            1,
            libc::MSG_PEEK | libc::MSG_DONTWAIT,
        )
    };
    match got {
        0 => false,
        n if n > 0 => true,
        _ => matches!(
            std::io::Error::last_os_error().raw_os_error(),
            Some(libc::EAGAIN | libc::EINTR)
        ),
    }
}

#[cfg(not(unix))]
fn open(_: i32) -> bool {
    false
}
