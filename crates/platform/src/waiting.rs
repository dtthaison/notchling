use crate::ours::Ours;
use std::io::{self, ErrorKind, IoSlice, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const TELL_EVERY: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum For {
    Data,
    Room,
}

pub trait Socket {
    fn number(&self) -> Option<i32>;
    fn far_end(&self) -> Option<SocketAddr>;
    fn near_end(&self) -> Option<SocketAddr> {
        None
    }
    fn set_nonblocking(&self, on: bool) -> io::Result<()>;
    fn set_timeout(&self, what: For, within: Duration) -> io::Result<()>;
}

impl<S: Socket> Socket for &S {
    fn number(&self) -> Option<i32> {
        (**self).number()
    }

    fn far_end(&self) -> Option<SocketAddr> {
        (**self).far_end()
    }

    fn near_end(&self) -> Option<SocketAddr> {
        (**self).near_end()
    }

    fn set_nonblocking(&self, on: bool) -> io::Result<()> {
        (**self).set_nonblocking(on)
    }

    fn set_timeout(&self, what: For, within: Duration) -> io::Result<()> {
        (**self).set_timeout(what, within)
    }
}

impl Socket for TcpStream {
    #[cfg(unix)]
    fn number(&self) -> Option<i32> {
        use std::os::fd::AsRawFd;
        Some(self.as_raw_fd())
    }

    #[cfg(not(unix))]
    fn number(&self) -> Option<i32> {
        None
    }

    fn far_end(&self) -> Option<SocketAddr> {
        self.peer_addr().ok()
    }

    fn near_end(&self) -> Option<SocketAddr> {
        self.local_addr().ok()
    }

    fn set_nonblocking(&self, on: bool) -> io::Result<()> {
        TcpStream::set_nonblocking(self, on)
    }

    fn set_timeout(&self, what: For, within: Duration) -> io::Result<()> {
        match what {
            For::Data => self.set_read_timeout(Some(within)),
            For::Room => self.set_write_timeout(Some(within)),
        }
    }
}

#[cfg(unix)]
impl Socket for std::os::unix::net::UnixStream {
    fn number(&self) -> Option<i32> {
        use std::os::fd::AsRawFd;
        Some(self.as_raw_fd())
    }

    fn far_end(&self) -> Option<SocketAddr> {
        None
    }

    fn set_nonblocking(&self, on: bool) -> io::Result<()> {
        std::os::unix::net::UnixStream::set_nonblocking(self, on)
    }

    fn set_timeout(&self, what: For, within: Duration) -> io::Result<()> {
        match what {
            For::Data => self.set_read_timeout(Some(within)),
            For::Room => self.set_write_timeout(Some(within)),
        }
    }
}

impl<S: Socket> Socket for Arc<S> {
    fn number(&self) -> Option<i32> {
        (**self).number()
    }

    fn far_end(&self) -> Option<SocketAddr> {
        (**self).far_end()
    }

    fn near_end(&self) -> Option<SocketAddr> {
        (**self).near_end()
    }

    fn set_nonblocking(&self, on: bool) -> io::Result<()> {
        (**self).set_nonblocking(on)
    }

    fn set_timeout(&self, what: For, within: Duration) -> io::Result<()> {
        (**self).set_timeout(what, within)
    }
}

impl Socket for TcpListener {
    #[cfg(unix)]
    fn number(&self) -> Option<i32> {
        use std::os::fd::AsRawFd;
        Some(self.as_raw_fd())
    }

    #[cfg(not(unix))]
    fn number(&self) -> Option<i32> {
        None
    }

    #[cfg(unix)]
    fn far_end(&self) -> Option<SocketAddr> {
        use std::os::fd::{AsRawFd, FromRawFd};
        let as_stream = unsafe { TcpStream::from_raw_fd(self.as_raw_fd()) };
        std::mem::ManuallyDrop::new(as_stream).peer_addr().ok()
    }

    #[cfg(not(unix))]
    fn far_end(&self) -> Option<SocketAddr> {
        None
    }

    fn near_end(&self) -> Option<SocketAddr> {
        self.local_addr().ok()
    }

    fn set_nonblocking(&self, on: bool) -> io::Result<()> {
        TcpListener::set_nonblocking(self, on)
    }

    fn set_timeout(&self, _: For, _: Duration) -> io::Result<()> {
        Err(ErrorKind::Unsupported.into())
    }
}

#[cfg(unix)]
impl Socket for std::os::unix::net::UnixListener {
    fn number(&self) -> Option<i32> {
        use std::os::fd::AsRawFd;
        Some(self.as_raw_fd())
    }

    fn far_end(&self) -> Option<SocketAddr> {
        None
    }

    fn set_nonblocking(&self, on: bool) -> io::Result<()> {
        std::os::unix::net::UnixListener::set_nonblocking(self, on)
    }

    fn set_timeout(&self, _: For, _: Duration) -> io::Result<()> {
        Err(ErrorKind::Unsupported.into())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Born {
    socket: Option<(u64, u64)>,
    far_end: Option<SocketAddr>,
    near_end: Option<SocketAddr>,
}

impl Born {
    pub fn of(stream: &impl Socket) -> Born {
        Born {
            socket: stream.number().and_then(socket_at),
            far_end: stream.far_end(),
            near_end: stream.near_end(),
        }
    }

    pub fn is_still(&self, stream: &impl Socket) -> bool {
        let Some(number) = stream.number() else {
            return true;
        };
        if self.socket.is_none() || socket_at(number) != self.socket {
            return false;
        }
        match (self.far_end, stream.far_end()) {
            (then, Some(now)) => then == Some(now),
            (_, None) => stream
                .near_end()
                .is_none_or(|now| self.near_end == Some(now)),
        }
    }
}

#[cfg(unix)]
#[allow(clippy::unnecessary_cast)]
fn socket_at(number: i32) -> Option<(u64, u64)> {
    let mut info: libc::stat = unsafe { std::mem::zeroed() };
    let got = unsafe { libc::fstat(number, &mut info) };
    let socket = info.st_mode & libc::S_IFMT == libc::S_IFSOCK;
    (got == 0 && socket).then_some((info.st_dev as u64, info.st_ino as u64))
}

#[cfg(not(unix))]
fn socket_at(_: i32) -> Option<(u64, u64)> {
    None
}

pub struct Break {
    pub count: u64,
    pub os_error: Option<i32>,
}

#[derive(Default)]
struct Untold {
    count: u64,
    told_at: Option<Instant>,
}

pub struct Breaks {
    tell: Box<dyn Fn(Break) + Send + Sync>,
    untold: Mutex<Untold>,
}

impl Breaks {
    pub fn new(tell: impl Fn(Break) + Send + Sync + 'static) -> Arc<Breaks> {
        Arc::new(Breaks {
            tell: Box::new(tell),
            untold: Mutex::default(),
        })
    }

    pub fn note(&self, error: &io::Error) {
        self.note_at(error, Instant::now());
    }

    fn note_at(&self, error: &io::Error, now: Instant) {
        let code = error.raw_os_error();
        if code.is_none() || code == ENDING || the_other_sides_doing(error.kind()) {
            return;
        }
        let count = {
            let mut untold = self.untold.lock().unwrap_or_else(|e| e.into_inner());
            untold.count += 1;
            let waits = untold
                .told_at
                .is_some_and(|at| now.saturating_duration_since(at) < TELL_EVERY);
            if waits {
                return;
            }
            untold.told_at = Some(now);
            std::mem::take(&mut untold.count)
        };
        (self.tell)(Break {
            count,
            os_error: code,
        });
    }
}

#[cfg(target_os = "macos")]
const ENDING: Option<i32> = Some(libc::EPROTOTYPE);
#[cfg(not(target_os = "macos"))]
const ENDING: Option<i32> = None;

fn the_other_sides_doing(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::BrokenPipe
            | ErrorKind::ConnectionAborted
            | ErrorKind::ConnectionReset
            | ErrorKind::HostUnreachable
            | ErrorKind::Interrupted
            | ErrorKind::NetworkDown
            | ErrorKind::NetworkUnreachable
            | ErrorKind::NotConnected
            | ErrorKind::TimedOut
            | ErrorKind::WouldBlock
    )
}

pub fn waits_by_poll(stream: &impl Socket) -> io::Result<()> {
    stream.set_nonblocking(stream.number().is_some())
}

pub struct Waiting<S: Socket> {
    stream: Ours<S>,
    read_within: Duration,
    write_within: Duration,
    breaks: Option<Arc<Breaks>>,
}

impl<S: Socket> Waiting<S> {
    pub fn new(stream: Ours<S>, read_within: Duration, write_within: Duration) -> Waiting<S> {
        Waiting {
            stream,
            read_within,
            write_within,
            breaks: None,
        }
    }

    pub fn telling(mut self, breaks: Arc<Breaks>) -> Waiting<S> {
        self.breaks = Some(breaks);
        self
    }

    pub fn stream(&self) -> &S {
        &self.stream
    }

    pub fn is_ours(&self) -> bool {
        self.stream.is_ours()
    }

    pub fn has_data(&self) -> io::Result<bool> {
        if self.stream.number().is_none() {
            return Ok(true);
        }
        let came = ready(&*self.stream, For::Data, self.read_within);
        if let (Err(e), Some(breaks)) = (&came, &self.breaks) {
            breaks.note(e);
        }
        came
    }

    pub fn read_within(&mut self, within: Duration) {
        self.read_within = within;
    }

    fn done<T>(
        &mut self,
        what: For,
        act: impl FnMut(&mut S) -> io::Result<T>,
        ready: impl FnMut(&S, Duration) -> io::Result<bool>,
    ) -> io::Result<T> {
        let within = match what {
            For::Data => self.read_within,
            For::Room => self.write_within,
        };
        let born = self.stream.born();
        let done = match self.stream.number() {
            Some(_) => retried(&mut *self.stream, &born, within, act, ready),
            None => blocking(&mut *self.stream, what, within, act),
        };
        if let (Err(e), Some(breaks)) = (&done, &self.breaks) {
            breaks.note(e);
        }
        done
    }
}

fn blocking<S: Socket, T>(
    stream: &mut S,
    what: For,
    within: Duration,
    mut act: impl FnMut(&mut S) -> io::Result<T>,
) -> io::Result<T> {
    stream.set_timeout(what, within.max(Duration::from_millis(1)))?;
    act(stream)
}

fn retried<S: Socket, T>(
    stream: &mut S,
    born: &Born,
    within: Duration,
    mut act: impl FnMut(&mut S) -> io::Result<T>,
    mut ready: impl FnMut(&S, Duration) -> io::Result<bool>,
) -> io::Result<T> {
    let began = Instant::now();
    let mut left = within;
    loop {
        if !born.is_still(stream) {
            return Err(closed_behind_us());
        }
        match act(stream) {
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                if !ready(stream, left)? || left.is_zero() {
                    return Err(e);
                }
                left = within.saturating_sub(began.elapsed());
            }
            done => return done,
        }
    }
}

impl<S: Socket + Read> Read for Waiting<S> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let ready = |stream: &S, left| ready(stream, For::Data, left);
        self.done(For::Data, |stream| stream.read(buf), ready)
    }
}

impl<S: Socket + Write> Write for Waiting<S> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let ready = |stream: &S, left| ready(stream, For::Room, left);
        self.done(For::Room, |stream| stream.write(buf), ready)
    }

    fn write_vectored(&mut self, bufs: &[IoSlice<'_>]) -> io::Result<usize> {
        let ready = |stream: &S, left| ready(stream, For::Room, left);
        self.done(For::Room, |stream| stream.write_vectored(bufs), ready)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(unix)]
pub fn closed_behind_us() -> io::Error {
    io::Error::from_raw_os_error(libc::EBADF)
}

#[cfg(not(unix))]
pub fn closed_behind_us() -> io::Error {
    io::Error::from(ErrorKind::NotConnected)
}

#[cfg(unix)]
fn ready(stream: &impl Socket, what: For, within: Duration) -> io::Result<bool> {
    let Some(number) = stream.number() else {
        return Ok(false);
    };
    let mut watched = libc::pollfd {
        fd: number,
        events: match what {
            For::Data => libc::POLLIN,
            For::Room => libc::POLLOUT,
        },
        revents: 0,
    };
    let wait = libc::c_int::try_from(within.as_millis()).unwrap_or(libc::c_int::MAX);
    let got = unsafe { libc::poll(&mut watched, 1, wait.max(1)) };
    if got < 0 {
        let error = io::Error::last_os_error();
        return match error.kind() {
            ErrorKind::Interrupted => Ok(true),
            _ => Err(error),
        };
    }
    if watched.revents & libc::POLLNVAL != 0 {
        return Err(closed_behind_us());
    }
    Ok(got > 0)
}

#[cfg(not(unix))]
fn ready(_: &impl Socket, _: For, _: Duration) -> io::Result<bool> {
    Ok(false)
}

#[cfg(all(test, unix))]
#[path = "waiting_tests.rs"]
mod tests;
