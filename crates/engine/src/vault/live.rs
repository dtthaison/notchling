use super::exec::{self, Ended, Run, STOPPED_RUN};
use super::runner::{pump_marked, Verdict, COULD_NOT_RUN};
use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::process::{ChildStdin, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const TICK: Duration = Duration::from_millis(20);
const POLL_MS: libc::c_int = 50;
const CALM_POLL_MS: libc::c_int = 1000;
const LAST_WORDS_WAIT: Duration = Duration::from_secs(1);
pub const DRAIN_LIMIT: Duration = Duration::from_secs(10);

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

pub struct Ending<'a> {
    pub drain: Duration,
    pub last_words: &'a dyn Fn() -> Option<String>,
}

fn silent() -> Option<String> {
    None
}

impl Default for Ending<'_> {
    fn default() -> Self {
        Ending {
            drain: DRAIN_LIMIT,
            last_words: &silent,
        }
    }
}

struct Draining<'a, R> {
    from: R,
    over: &'a OnceLock<Instant>,
    cut: &'a AtomicBool,
    limit: Duration,
    owed: Option<usize>,
    extra: usize,
    spent: Duration,
}

impl<'a, R> Draining<'a, R> {
    fn new(
        from: R,
        over: &'a OnceLock<Instant>,
        cut: &'a AtomicBool,
        limit: Duration,
    ) -> Draining<'a, R> {
        Draining {
            from,
            over,
            cut,
            limit,
            owed: None,
            extra: 0,
            spent: Duration::ZERO,
        }
    }

    fn cut_short(&self) -> io::Result<usize> {
        self.cut.store(true, Ordering::SeqCst);
        Ok(0)
    }
}

impl<R: Read + AsRawFd> Read for Draining<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let fd = self.from.as_raw_fd();
        loop {
            let over = self.over.get().is_some();
            if over && self.owed.is_none() {
                self.owed = Some(waiting(fd));
            }
            let owed = self.owed.unwrap_or(0);
            if over && owed == 0 && (self.spent >= self.limit || self.extra > exec::MAX_OUTPUT) {
                return self.cut_short();
            }
            let began = Instant::now();
            let wait = if over { POLL_MS } else { CALM_POLL_MS };
            if ready(fd, libc::POLLIN, wait) {
                let room = if owed > 0 {
                    buf.len().min(owed)
                } else {
                    buf.len()
                };
                let n = self.from.read(&mut buf[..room])?;
                if owed > 0 {
                    self.owed = Some(owed.saturating_sub(n));
                } else if over {
                    self.extra += n;
                    self.spent += began.elapsed();
                }
                return Ok(n);
            }
            if over {
                return self.cut_short();
            }
        }
    }
}

fn waiting(fd: RawFd) -> usize {
    let mut count: libc::c_int = 0;
    if unsafe { libc::ioctl(fd, libc::FIONREAD, &mut count) } != 0 {
        return 0;
    }
    usize::try_from(count).unwrap_or(0)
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

fn stop(streams: &Streams, ending: &Ending<'_>) {
    if let Some(line) = (ending.last_words)() {
        let _ = streams.err.set_write_timeout(Some(LAST_WORDS_WAIT));
        let _ = (&streams.err).write_all(line.as_bytes());
    }
    streams.shut();
}

pub fn run(
    request: &Run,
    secrets: &BTreeMap<String, String>,
    hide: &BTreeMap<String, String>,
    streams: &Streams,
    still: &(dyn Fn() -> bool + Sync),
    ending: &Ending<'_>,
) -> i32 {
    let exit = started(request, secrets, hide, streams, (still, ending));
    streams.shut();
    exit
}

fn started(
    request: &Run,
    secrets: &BTreeMap<String, String>,
    hide: &BTreeMap<String, String>,
    streams: &Streams,
    (still, ending): (&(dyn Fn() -> bool + Sync), &Ending<'_>),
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
    let kept = exec::RUNNING.keep(child.id());
    let (Some(stdin), Some(stdout), Some(stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        let _ = child.kill();
        let _ = child.wait();
        return failed("Couldn't open the command's pipes.\n".to_string());
    };
    let over = OnceLock::new();
    let (out_cut, err_cut) = (AtomicBool::new(false), AtomicBool::new(false));
    let out_from = Draining::new(stdout, &over, &out_cut, ending.drain);
    let err_from = Draining::new(stderr, &over, &err_cut, ending.drain);
    let verdict = Verdict::default();
    std::thread::scope(|scope| {
        scope.spawn(|| feed(&streams.io, stdin, &over));
        let out_marks = (&out_cut, &verdict);
        let err_marks = (&err_cut, &verdict);
        let out = scope.spawn(move || pump_marked(out_from, hide, &mut &streams.io, out_marks));
        let err = scope.spawn(move || pump_marked(err_from, hide, &mut &streams.err, err_marks));
        let Ended {
            exit,
            mut revoked,
            whole,
        } = exec::wait(&mut child, None, still, (&|| stop(streams, ending), true));
        drop(kept);
        verdict.set(whole);
        let _ = over.set(Instant::now());
        while !(out.is_finished() && err.is_finished()) {
            if !revoked && !still() {
                revoked = true;
                stop(streams, ending);
            }
            std::thread::sleep(TICK);
        }
        revoked = revoked || !still();
        streams.shut();
        if revoked {
            STOPPED_RUN
        } else {
            exit
        }
    })
}
