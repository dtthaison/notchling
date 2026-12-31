use super::*;
use std::net::TcpListener;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;

const LONG: usize = 2_000_000;
const WAIT: Duration = Duration::from_secs(10);

fn pair() -> (UnixStream, UnixStream) {
    let (ours, theirs) = UnixStream::pair().unwrap();
    waits_by_poll(&ours).unwrap();
    theirs.set_read_timeout(Some(WAIT)).unwrap();
    (ours, theirs)
}

fn waiting(stream: &UnixStream, read: Duration, write: Duration) -> Waiting<&UnixStream> {
    Waiting::new(stream, Born::of(stream), read, write)
}

fn give_the_number_of(ours: &UnixStream, to: &UnixStream) {
    let got = unsafe { libc::dup2(to.as_raw_fd(), ours.as_raw_fd()) };
    assert_eq!(got, ours.as_raw_fd());
}

fn nothing_came(stream: &mut UnixStream) -> bool {
    stream.set_nonblocking(true).unwrap();
    let mut some = [0u8; 8];
    let got = stream.read(&mut some);
    got.is_err_and(|e| e.kind() == ErrorKind::WouldBlock)
}

#[test]
fn a_read_waits_for_its_time_and_takes_what_comes() {
    let (ours, mut theirs) = pair();
    let mut waiting = waiting(&ours, Duration::from_millis(60), Duration::ZERO);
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
    let (ours, _theirs) = pair();
    let within = Duration::from_millis(30);
    let began = Instant::now();
    let got = retried(
        &mut &ours,
        &Born::of(&ours),
        within,
        |_| Err::<(), _>(io::Error::from(ErrorKind::WouldBlock)),
        |_, _| Ok(true),
    );
    assert_eq!(got.unwrap_err().kind(), ErrorKind::WouldBlock);
    assert!((within..Duration::from_secs(5)).contains(&began.elapsed()));
}

#[test]
fn a_long_write_waits_for_room_and_gives_up_on_a_reader_that_stopped() {
    let (ours, mut theirs) = pair();
    let mut waiting = waiting(&ours, Duration::ZERO, Duration::from_millis(200));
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

#[test]
fn a_number_that_went_to_another_connection_gets_no_line_of_ours() {
    let (ours, _theirs) = pair();
    let (other, mut others) = pair();
    let mut waiting = waiting(&ours, Duration::ZERO, WAIT);
    waiting.write_all(b"before").unwrap();
    give_the_number_of(&ours, &other);
    let error = waiting.write_all(b"for the first").unwrap_err();
    assert_eq!(error.raw_os_error(), Some(libc::EBADF));
    assert!(!waiting.is_ours());
    assert!(nothing_came(&mut others));
}

#[test]
fn a_number_that_changes_hands_during_the_wait_is_not_read_from() {
    let (ours, _theirs) = pair();
    let (other, mut others) = pair();
    others.write_all(b"not for us").unwrap();
    let mut some = [0u8; 32];
    let got = retried(
        &mut &ours,
        &Born::of(&ours),
        WAIT,
        |stream| stream.read(&mut some),
        |_, _| {
            give_the_number_of(&ours, &other);
            Ok(true)
        },
    );
    assert_eq!(got.unwrap_err().raw_os_error(), Some(libc::EBADF));
    let mut whole = [0u8; 32];
    assert_eq!((&other).read(&mut whole).unwrap(), 10, "all of it is left");
}

#[test]
fn two_sockets_never_read_as_the_same_one() {
    let pairs: Vec<_> = (0..20).map(|_| UnixStream::pair().unwrap()).collect();
    let ends: Vec<_> = pairs.iter().flat_map(|(a, b)| [a, b]).collect();
    for (n, end) in ends.iter().enumerate() {
        let born = Born::of(*end);
        for (m, other) in ends.iter().enumerate() {
            assert_eq!(born.is_still(*other), n == m, "{n} and {m}");
        }
    }
    let first = Born::of(ends[0]);
    drop(pairs);
    let (next, _) = UnixStream::pair().unwrap();
    assert!(!first.is_still(&next), "nor after a number is reused");
}

#[test]
fn two_network_connections_are_told_apart_by_their_other_side() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let to = listener.local_addr().unwrap();
    let one = TcpStream::connect(to).unwrap();
    let first = listener.accept().unwrap().0;
    let _two = TcpStream::connect(to).unwrap();
    let second = listener.accept().unwrap().0;
    let born = Born::of(&first);
    assert!(born.is_still(&first));
    assert!(!born.is_still(&second));
    drop(one);
    assert!(born.is_still(&first), "a client that left changes nothing");
}

#[test]
fn a_break_is_told_at_once_and_then_once_a_minute_with_its_count() {
    let told = Arc::new(Mutex::new(Vec::new()));
    let breaks = {
        let told = told.clone();
        Breaks::new(move |b| told.lock().unwrap().push((b.count, b.os_error)))
    };
    let start = Instant::now();
    let lost = io::Error::from_raw_os_error(libc::EBADF);
    let at = |secs| start + Duration::from_secs(secs);
    breaks.note_at(&lost, start);
    for secs in 1..40 {
        breaks.note_at(&lost, at(secs));
    }
    for left in [libc::EPIPE, libc::ECONNRESET, libc::ETIMEDOUT, libc::EAGAIN] {
        breaks.note_at(&io::Error::from_raw_os_error(left), at(61));
    }
    #[cfg(target_os = "macos")]
    breaks.note_at(&io::Error::from_raw_os_error(libc::EPROTOTYPE), at(61));
    breaks.note_at(&io::Error::other("no such frame"), at(61));
    let code = Some(libc::EBADF);
    assert_eq!(*told.lock().unwrap(), [(1, code)], "a client may leave");
    breaks.note_at(&lost, at(62));
    assert_eq!(*told.lock().unwrap(), [(1, code), (40, code)]);
}

#[test]
fn a_lost_connection_tells_of_itself_and_a_quiet_one_does_not() {
    let told = Arc::new(Mutex::new(Vec::new()));
    let breaks = {
        let told = told.clone();
        Breaks::new(move |b| told.lock().unwrap().push(b.os_error))
    };
    let (ours, theirs) = pair();
    let (other, _others) = pair();
    let mut line = waiting(&ours, Duration::ZERO, WAIT).telling(breaks);
    let mut some = [0u8; 8];
    assert!(line.read(&mut some).is_err(), "nothing came");
    assert!(told.lock().unwrap().is_empty());
    give_the_number_of(&ours, &other);
    assert!(line.read(&mut some).is_err());
    assert_eq!(*told.lock().unwrap(), [Some(libc::EBADF)]);
    drop(theirs);
}
