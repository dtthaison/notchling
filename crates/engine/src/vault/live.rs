use super::exec::{self, Ended, Run, STOPPED_RUN};
use super::runner::{pump, COULD_NOT_RUN};
use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::process::{ChildStdin, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const TICK: Duration = Duration::from_millis(20);
const POLL_MS: libc::c_int = 50;
const CALM_POLL_MS: libc::c_int = 1000;
const DRAIN_LIMIT: Duration = Duration::from_secs(10);

pub struct Streams {
    pub io: UnixStream,
    pub err: UnixStream,
}

impl Streams {
    fn shut(&self) {
        let _ = self.io.shutdown(Shutdown::Both);
        let _ = self.err.shutdown(Shutdown::Both);
    }
}

struct Draining<'a, R> {
    from: R,
    over: &'a OnceLock<Instant>,
    after: usize,
}

impl<'a, R> Draining<'a, R> {
    fn new(from: R, over: &'a OnceLock<Instant>) -> Draining<'a, R> {
        Draining {
            from,
            over,
            after: 0,
        }
    }
}

impl<R: Read + AsRawFd> Read for Draining<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let over = self.over.get().copied();
            let late = over.is_some_and(|at| at.elapsed() > DRAIN_LIMIT);
            if late || self.after > exec::MAX_OUTPUT {
                return Ok(0);
            }
            let wait = if over.is_some() {
                POLL_MS
            } else {
                CALM_POLL_MS
            };
            if ready(self.from.as_raw_fd(), libc::POLLIN, wait) {
                let n = self.from.read(buf)?;
                if over.is_some() {
                    self.after += n;
                }
                return Ok(n);
            }
            if over.is_some() {
                return Ok(0);
            }
        }
    }
}

fn ready(fd: RawFd, events: libc::c_short, wait: libc::c_int) -> bool {
    let mut watched = libc::pollfd {
        fd,
        events,
        revents: 0,
    };
    let got = unsafe { libc::poll(&mut watched, 1, wait) };
    got > 0 && watched.revents != 0
}

fn feed(mut from: &UnixStream, mut to: ChildStdin, over: &OnceLock<Instant>) {
    let fd = to.as_raw_fd();
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return;
    }
    let mut buf = vec![0u8; 16 * 1024];
    loop {
        let n = match from.read(&mut buf) {
            Ok(0) => return,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return,
        };
        let mut left = &buf[..n];
        while !left.is_empty() {
            if over.get().is_some() {
                return;
            }
            match to.write(left) {
                Ok(written) => left = &left[written..],
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    ready(fd, libc::POLLOUT, POLL_MS);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => return,
            }
        }
    }
}

pub fn run(
    request: &Run,
    secrets: &BTreeMap<String, String>,
    hide: &BTreeMap<String, String>,
    streams: &Streams,
    still: &(dyn Fn() -> bool + Sync),
) -> i32 {
    let exit = started(request, secrets, hide, streams, still);
    streams.shut();
    exit
}

fn started(
    request: &Run,
    secrets: &BTreeMap<String, String>,
    hide: &BTreeMap<String, String>,
    streams: &Streams,
    still: &(dyn Fn() -> bool + Sync),
) -> i32 {
    let failed = |line: String| {
        let _ = (&streams.err).write_all(line.as_bytes());
        COULD_NOT_RUN
    };
    let Some(mut command) = exec::prepared(request, secrets) else {
        return failed("No command to run.\n".to_string());
    };
    command.stdin(Stdio::piped());
    if !still() {
        return STOPPED_RUN;
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => return failed(format!("Couldn't run {}: {e}\n", request.argv[0])),
    };
    let (Some(stdin), Some(stdout), Some(stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        let _ = child.kill();
        let _ = child.wait();
        return failed("Couldn't open the command's pipes.\n".to_string());
    };
    let over = OnceLock::new();
    std::thread::scope(|scope| {
        scope.spawn(|| feed(&streams.io, stdin, &over));
        let out = scope.spawn(|| pump(Draining::new(stdout, &over), hide, &mut &streams.io));
        let err = scope.spawn(|| pump(Draining::new(stderr, &over), hide, &mut &streams.err));
        let Ended { exit, mut revoked } = exec::wait(&mut child, None, still, &|| streams.shut());
        let _ = over.set(Instant::now());
        while !revoked && !(out.is_finished() && err.is_finished()) {
            if still() {
                std::thread::sleep(TICK);
            } else {
                revoked = true;
                streams.shut();
            }
        }
        revoked = revoked || !still();
        let _ = out.join();
        let _ = err.join();
        streams.shut();
        if revoked {
            STOPPED_RUN
        } else {
            exit
        }
    })
}
