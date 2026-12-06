use super::*;
use crate::tools::acp::Output;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::time::Duration;

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("nl-sock-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("run")).unwrap();
    dir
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
    assert!(SocketDial::new(&home).dial("abc").is_none());
    let stale = home.join("run").join("abc.sock");
    drop(UnixListener::bind(&stale).unwrap());
    assert!(stale.exists());
    assert!(connect(&home, "abc").is_none());
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn a_dialed_socket_carries_lines_both_ways() {
    let home = temp("dial");
    let path = sock_path(&home, "abc").unwrap();
    let listener = UnixListener::bind(&path).unwrap();
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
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
    let Spawned {
        mut process,
        output,
    } = SocketDial::new(&home).dial("abc").unwrap();
    process.write_line("hello").unwrap();
    let got = output.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(got, Output::Line("echo hello".to_string()));
    assert_eq!(server.join().unwrap(), "hello\n");
    process.killer().kill();
    let _ = std::fs::remove_dir_all(&home);
}
