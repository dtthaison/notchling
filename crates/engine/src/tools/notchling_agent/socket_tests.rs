use super::*;
use crate::tools::acp::{Output, Spawned};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::time::Duration;

fn temp(name: &str) -> std::path::PathBuf {
    let dir = crate::test_tmp::short_temp().join(format!("nlse-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("run")).unwrap();
    dir
}

fn accept_within(listener: &UnixListener, wait: Duration) -> UnixStream {
    let until = std::time::Instant::now() + wait;
    loop {
        match listener.accept() {
            Ok((stream, _)) => return stream,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(std::time::Instant::now() < until, "nobody dialed");
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => panic!("{e}"),
        }
    }
}

#[test]
fn only_the_same_user_is_let_in() {
    assert!(same_user(501, 501));
    assert!(!same_user(0, 501));
    assert!(!same_user(502, 501));
}

#[test]
fn the_peer_of_a_pair_is_this_user() {
    let (a, b) = UnixStream::pair().unwrap();
    assert_eq!(peer_uid(&a), Some(current_uid()));
    assert_eq!(peer_uid(&b), Some(current_uid()));
}

#[test]
fn nothing_answers_when_there_is_no_socket() {
    let home = temp("none");
    assert!(connect(&home, "abc").is_none());
    assert!(matches!(SocketDial::new(&home).dial("abc"), Dialed::Absent));
    let stale = home.join("run").join("abc.sock");
    drop(UnixListener::bind(&stale).unwrap());
    assert!(stale.exists());
    assert!(connect(&home, "abc").is_none());
    assert!(matches!(reach(&home, "abc"), Reach::Absent));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn a_dialed_socket_carries_lines_both_ways() {
    let home = temp("dial");
    let path = sock_path(&home, "abc").unwrap();
    let listener = UnixListener::bind(&path).unwrap();
    listener.set_nonblocking(true).unwrap();
    let server = std::thread::spawn(move || {
        let stream = accept_within(&listener, Duration::from_secs(10));
        stream.set_nonblocking(false).unwrap();
        (&stream)
            .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"_notchling/attached\",\"params\":{}}\n")
            .unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let mut writer = stream;
        writer.write_all(format!("echo {line}").as_bytes()).unwrap();
        line
    });
    let Dialed::Attached(Spawned {
        mut process,
        output,
    }) = SocketDial::new(&home).dial("abc")
    else {
        panic!("the socket did not take us");
    };
    process.write_line("hello").unwrap();
    let got = output.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(got, Output::Line("echo hello".to_string()));
    assert_eq!(server.join().unwrap(), "hello\n");
    process.killer().kill();
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn a_busy_socket_says_so_and_is_not_handed_over() {
    let home = temp("busy");
    let path = sock_path(&home, "abc").unwrap();
    let listener = UnixListener::bind(&path).unwrap();
    listener.set_nonblocking(true).unwrap();
    let server = std::thread::spawn(move || {
        let stream = accept_within(&listener, Duration::from_secs(10));
        stream.set_nonblocking(false).unwrap();
        let _ = (&stream)
            .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"_notchling/busy\",\"params\":{}}\n");
    });
    assert!(matches!(SocketDial::new(&home).dial("abc"), Dialed::Busy));
    server.join().unwrap();
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn long_ids_in_a_deep_home_do_not_share_a_socket() {
    let home = std::path::PathBuf::from(format!("/tmp/{}", "d".repeat(61)));
    let a = sock_path(&home, "0123456789ab-first-session-id-000000").unwrap();
    let b = sock_path(&home, "0123456789ab-other-session-id-000000").unwrap();
    assert_ne!(a, b);
    assert!(a.as_os_str().len() <= super::super::lease::sock_max());
    assert_eq!(a.file_name().map(|name| name.len()), Some(22));
}

#[test]
fn an_id_that_could_leave_the_folder_has_no_socket() {
    let home = std::path::PathBuf::from("/tmp/h");
    assert!(sock_path(&home, "../x").is_none());
    assert!(sock_path(&home, "a/b").is_none());
    assert!(sock_path(&home, "").is_none());
    assert!(sock_path(&home, "abc-123").is_some());
}

const ATTACHED: &[u8] = b"{\"method\":\"_notchling/attached\"}\n";

#[test]
fn an_interrupted_read_of_the_hello_is_tried_again() {
    let mut bytes = ATTACHED.iter();
    let mut interrupted = false;
    let read = |_: Duration| {
        if !std::mem::replace(&mut interrupted, true) {
            return Err(ErrorKind::Interrupted.into());
        }
        Ok(bytes.next().copied())
    };
    assert_eq!(greeted(read, Duration::from_secs(10)), Hello::Attached);
}

#[test]
fn the_hello_has_one_deadline_for_the_whole_line() {
    let wait = Duration::from_millis(30);
    let (mut longest, mut shortest) = (Duration::ZERO, wait);
    let read = |left: Duration| {
        longest = longest.max(left);
        shortest = shortest.min(left);
        Err(ErrorKind::Interrupted.into())
    };
    assert_eq!(greeted(read, wait), Hello::Unknown);
    assert!(longest <= wait);
    assert!(shortest >= Duration::from_millis(1));
}

#[test]
fn only_a_busy_line_means_busy() {
    let long = Duration::from_secs(10);
    let mut busy = b"{\"method\":\"_notchling/busy\"}\n".iter();
    assert_eq!(greeted(|_| Ok(busy.next().copied()), long), Hello::Busy);
    let mut other = b"{\"method\":\"session/update\"}\n".iter();
    assert_eq!(greeted(|_| Ok(other.next().copied()), long), Hello::Unknown);
    assert_eq!(greeted(|_| Ok(Some(b'x')), long), Hello::Unknown);
    assert_eq!(greeted(|_| Ok(None), long), Hello::Unknown);
    let broken = |_: Duration| Err(ErrorKind::ConnectionReset.into());
    assert_eq!(greeted(broken, long), Hello::Unknown);
}

#[test]
fn a_socket_path_always_leaves_room_to_bind_it() {
    use super::super::lease::{sock_max, NEST_ROOM};
    for pad in 40..=110 {
        let home = std::path::PathBuf::from(format!("/tmp/{}", "d".repeat(pad)));
        let run = home.join("run").as_os_str().len();
        let named = sock_path(&home, "s1");
        assert_eq!(named.is_some(), run + NEST_ROOM <= sock_max(), "{run}");
        let long = sock_path(&home, "0123456789ab-first-session-id-000000");
        assert!(long.is_none_or(|path| path.as_os_str().len() <= sock_max()));
    }
    assert!(sock_max() >= 91);
}

#[test]
fn a_socket_that_hangs_up_without_a_hello_is_absent_so_the_session_can_be_spawned() {
    let home = temp("gone");
    let path = sock_path(&home, "abc").unwrap();
    let listener = UnixListener::bind(&path).unwrap();
    listener.set_nonblocking(true).unwrap();
    let server = std::thread::spawn(move || {
        drop(accept_within(&listener, Duration::from_secs(10)));
    });
    assert!(matches!(SocketDial::new(&home).dial("abc"), Dialed::Absent));
    server.join().unwrap();
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn a_busy_line_is_still_read_after_the_terminal_hung_up() {
    let (mut theirs, ours) = UnixStream::pair().unwrap();
    theirs
        .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"_notchling/busy\",\"params\":{}}\n")
        .unwrap();
    drop(theirs);
    assert_eq!(hello(&ours), Hello::Busy);
    let (theirs, ours) = UnixStream::pair().unwrap();
    drop(theirs);
    assert_eq!(hello(&ours), Hello::Unknown);
}

#[test]
fn a_read_with_almost_no_time_left_does_not_keep_an_older_longer_timeout() {
    let (theirs, ours) = UnixStream::pair().unwrap();
    ours.set_read_timeout(Some(Duration::from_secs(3600)))
        .unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(read_byte(&ours, Duration::from_nanos(500)).is_err());
    });
    let timed_out = rx.recv_timeout(Duration::from_secs(10));
    drop(theirs);
    assert_eq!(timed_out, Ok(true), "the read outlived its deadline");
}
