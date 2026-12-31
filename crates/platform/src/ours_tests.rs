use super::*;
use std::cell::Cell;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::net::UnixStream;
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(10);

fn error<T>(code: i32) -> io::Result<T> {
    Err(io::Error::from_raw_os_error(code))
}

fn bound() -> io::Result<TcpListener> {
    TcpListener::bind(("127.0.0.1", 0))
}

#[test]
fn a_stream_whose_number_went_to_someone_else_is_forgotten_and_not_closed() {
    let (ours, _theirs) = UnixStream::pair().unwrap();
    let (other, mut others) = UnixStream::pair().unwrap();
    let number = ours.as_raw_fd();
    let ours = Ours::new(ours);
    assert!(ours.is_ours());
    assert_eq!(unsafe { libc::dup2(other.as_raw_fd(), number) }, number);
    drop(other);
    assert!(!ours.is_ours());
    drop(ours);
    others.write_all(b"for the new owner").unwrap();
    let mut new = unsafe { UnixStream::from_raw_fd(number) };
    new.set_read_timeout(Some(WAIT)).unwrap();
    let mut some = [0u8; 17];
    new.read_exact(&mut some).unwrap();
    assert_eq!(&some, b"for the new owner");
}

#[test]
fn a_stream_that_is_still_ours_closes_and_one_it_lent_does_not_close_it() {
    let (ours, mut theirs) = UnixStream::pair().unwrap();
    theirs.set_read_timeout(Some(WAIT)).unwrap();
    let ours = Ours::new(ours);
    drop(ours.lent());
    (&*ours).write_all(b"a").unwrap();
    let mut some = [0u8; 4];
    assert_eq!(theirs.read(&mut some).unwrap(), 1);
    drop(ours);
    assert_eq!(theirs.read(&mut some).unwrap(), 0, "the other side sees it");
}

#[test]
fn a_listener_lost_three_times_in_a_row_is_dropped_and_bound_by_the_next_call() {
    let first = bound().unwrap();
    let at = first.local_addr().unwrap();
    let mut listening = Listening::new(first);
    let binds = Cell::new(0);
    let mut accept = |code: i32| {
        let bind = || {
            binds.set(binds.get() + 1);
            TcpListener::bind(at)
        };
        let got = listening.accept(|_| error::<()>(code), bind);
        (got.unwrap_err().raw_os_error(), binds.get())
    };
    for code in [libc::EBADF, libc::EBADF, libc::EAGAIN, libc::EBADF] {
        assert_eq!(accept(code), (Some(code), 0), "not three in a row");
    }
    for code in [libc::EMFILE, libc::EBADF, libc::ENOTSOCK, libc::EBADF] {
        assert_eq!(accept(code), (Some(code), 0));
    }
    assert_eq!(accept(libc::EBADF), (Some(libc::EBADF), 1), "bound again");
    assert_eq!(accept(libc::EAGAIN), (Some(libc::EAGAIN), 1), "and kept");
    let again = listening.listener().map(|l| l.local_addr().unwrap());
    assert_eq!(again, Some(at));
}

#[test]
fn a_bind_that_fails_is_told_and_tried_again_by_the_next_call() {
    let mut listening = Listening::new(bound().unwrap());
    for _ in 0..3 {
        let lost = listening.accept(|_| error::<()>(libc::EBADF), bound);
        assert!(lost.is_err());
    }
    for _ in 0..4 {
        let taken = listening.accept(|_| Ok(()), || error(libc::EADDRINUSE));
        assert_eq!(taken.unwrap_err().raw_os_error(), Some(libc::EADDRINUSE));
        assert!(listening.listener().is_none());
    }
    listening.accept(|_| Ok(()), bound).unwrap();
    let to = listening.listener().unwrap().local_addr().unwrap();
    let _client = TcpStream::connect(to).unwrap();
    listening.accept(|l| l.accept(), bound).unwrap();
}

#[test]
fn a_listener_whose_number_is_a_connection_now_is_lost_and_leaves_it_open() {
    let listener = bound().unwrap();
    let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (served, _) = listener.accept().unwrap();
    let number = listener.as_raw_fd();
    let mut listening = Listening::new(listener);
    assert_eq!(unsafe { libc::dup2(served.as_raw_fd(), number) }, number);
    for _ in 0..3 {
        assert!(listening.listener().is_some());
        assert!(listening.accept(|l| l.accept(), bound).is_err());
    }
    assert!(listening.listener().is_none());
    let kept = unsafe { TcpStream::from_raw_fd(number) };
    assert_eq!(kept.peer_addr().unwrap(), client.local_addr().unwrap());
}
