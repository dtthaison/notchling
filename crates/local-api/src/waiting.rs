use crate::transport::Stream;
use std::io::{self, ErrorKind, Read, Write};
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
enum For {
    Data,
    Room,
}

pub(crate) struct Waiting<'a> {
    stream: &'a Stream,
    read_within: Duration,
    write_within: Duration,
}

impl<'a> Waiting<'a> {
    pub(crate) fn new(
        stream: &'a Stream,
        read_within: Duration,
        write_within: Duration,
    ) -> Waiting<'a> {
        Waiting {
            stream,
            read_within,
            write_within,
        }
    }
}

fn retried<T>(
    within: Duration,
    mut act: impl FnMut() -> io::Result<T>,
    mut ready: impl FnMut(Duration) -> io::Result<bool>,
) -> io::Result<T> {
    let began = Instant::now();
    let mut left = within;
    loop {
        match act() {
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                if !ready(left)? || left.is_zero() {
                    return Err(e);
                }
                left = within.saturating_sub(began.elapsed());
            }
            done => return done,
        }
    }
}

impl Read for Waiting<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut stream = self.stream;
        retried(
            self.read_within,
            || stream.read(buf),
            |left| ready(self.stream, For::Data, left),
        )
    }
}

impl Write for Waiting<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut stream = self.stream;
        retried(
            self.write_within,
            || stream.write(buf),
            |left| ready(self.stream, For::Room, left),
        )
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(unix)]
fn ready(stream: &Stream, what: For, within: Duration) -> io::Result<bool> {
    use std::os::fd::AsRawFd;
    let mut watched = libc::pollfd {
        fd: stream.as_raw_fd(),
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
        return Err(io::Error::from_raw_os_error(libc::EBADF));
    }
    Ok(got > 0)
}

#[cfg(not(unix))]
fn ready(stream: &Stream, _: For, _: Duration) -> io::Result<bool> {
    match *stream {}
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    const LONG: usize = 2_000_000;

    fn pair() -> (Stream, Stream) {
        let (ours, theirs) = Stream::pair().unwrap();
        ours.set_nonblocking(true).unwrap();
        (ours, theirs)
    }

    #[test]
    fn a_read_waits_for_its_time_and_takes_what_comes() {
        let (ours, mut theirs) = pair();
        let mut waiting = Waiting::new(&ours, Duration::from_millis(60), Duration::ZERO);
        let mut some = [0u8; 8];
        let began = Instant::now();
        let error = waiting.read(&mut some).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::WouldBlock);
        assert!(began.elapsed() >= Duration::from_millis(50));
        theirs.write_all(b"abc").unwrap();
        assert_eq!(waiting.read(&mut some).unwrap(), 3);
        drop(theirs);
        assert_eq!(waiting.read(&mut some).unwrap(), 0, "the other side left");
    }

    #[test]
    fn a_wait_that_is_always_ready_and_never_gets_anything_still_ends() {
        let within = Duration::from_millis(30);
        let began = Instant::now();
        let got = retried(
            within,
            || Err::<(), _>(io::Error::from(ErrorKind::WouldBlock)),
            |_| Ok(true),
        );
        assert_eq!(got.unwrap_err().kind(), ErrorKind::WouldBlock);
        assert!((within..Duration::from_secs(5)).contains(&began.elapsed()));
    }

    #[test]
    fn a_long_write_waits_for_room_and_gives_up_on_a_reader_that_stopped() {
        let (ours, mut theirs) = pair();
        let mut waiting = Waiting::new(&ours, Duration::ZERO, Duration::from_millis(200));
        let reader = std::thread::spawn(move || {
            let mut all = vec![0u8; LONG];
            theirs.read_exact(&mut all).unwrap();
            theirs
        });
        waiting.write_all(&vec![7u8; LONG]).unwrap();
        let theirs = reader.join().unwrap();
        let error = waiting.write_all(&vec![7u8; LONG]).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::WouldBlock);
        drop(theirs);
        let error = waiting.write_all(&vec![7u8; LONG]).unwrap_err();
        assert_ne!(error.kind(), ErrorKind::WouldBlock);
    }
}
