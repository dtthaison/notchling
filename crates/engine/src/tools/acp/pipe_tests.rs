use super::*;
use crate::tools::acp::{Connection, Handler};
use serde_json::{json, Value};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};

const IDLE: Duration = LOOK_AGAIN.saturating_mul(3);

#[derive(Debug, Clone, PartialEq)]
enum Heard {
    Note(String, Value),
    Request(Value, String, Value),
    Exit(Option<String>),
}

struct Recorder(Mutex<Sender<Heard>>);

impl Recorder {
    fn send(&self, heard: Heard) {
        let _ = self.0.lock().unwrap().send(heard);
    }
}

impl Handler for Recorder {
    fn notification(&self, method: &str, params: &Value) {
        self.send(Heard::Note(method.into(), params.clone()));
    }
    fn request(&self, id: &Value, method: &str, params: &Value) {
        self.send(Heard::Request(id.clone(), method.into(), params.clone()));
    }
    fn exit(&self, message: Option<String>) {
        self.send(Heard::Exit(message));
    }
}

fn connect(end: PipeEnd, name: &str) -> (Connection, Receiver<Heard>) {
    let (tx, rx) = channel();
    let conn = Connection::over(end.reader, end.writer, name);
    conn.start(Arc::new(Recorder(Mutex::new(tx))));
    (conn, rx)
}

fn rig() -> (Connection, Receiver<Heard>, Connection, Receiver<Heard>) {
    let (a, b) = pair();
    let (client, client_rx) = connect(a, "Client");
    let (server, server_rx) = connect(b, "Server");
    (client, client_rx, server, server_rx)
}

fn heard(rx: &Receiver<Heard>) -> Heard {
    rx.recv_timeout(Duration::from_secs(10)).expect("a message")
}

#[test]
fn a_request_and_its_response_cross_the_pipe() {
    let (client, _client_rx, server, server_rx) = rig();
    let (tx, answer) = channel();
    assert!(client.request(
        "session/new",
        json!({"cwd": "/tmp"}),
        Box::new(move |r| {
            let _ = tx.send(r);
        }),
    ));
    let Heard::Request(id, method, params) = heard(&server_rx) else {
        panic!("a request");
    };
    assert_eq!(method, "session/new");
    assert_eq!(params["cwd"], "/tmp");
    server.respond(&id, json!({"sessionId": "s1"}));
    let result = answer.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(result.unwrap()["sessionId"], "s1");
}

#[test]
fn an_error_response_comes_back_as_an_error() {
    let (client, _client_rx, server, server_rx) = rig();
    let (tx, answer) = channel();
    client.request(
        "nope",
        json!({}),
        Box::new(move |r| {
            let _ = tx.send(r);
        }),
    );
    let Heard::Request(id, _, _) = heard(&server_rx) else {
        panic!("a request");
    };
    server.respond_error(&id, -32601, "no such method");
    let result = answer.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(result, Err("no such method".to_string()));
}

#[test]
fn a_notification_goes_each_way() {
    let (client, client_rx, server, server_rx) = rig();
    client.notify("session/cancel", json!({"sessionId": "s1"}));
    assert_eq!(
        heard(&server_rx),
        Heard::Note("session/cancel".into(), json!({"sessionId": "s1"}))
    );
    server.notify("session/update", json!({"update": {"a": 1}}));
    assert_eq!(
        heard(&client_rx),
        Heard::Note("session/update".into(), json!({"update": {"a": 1}}))
    );
}

#[test]
fn a_peer_that_closes_ends_the_other_with_exit_and_fails_what_waits() {
    let (client, client_rx, server, server_rx) = rig();
    let (tx, answer) = channel();
    client.request(
        "slow",
        json!({}),
        Box::new(move |r| {
            let _ = tx.send(r);
        }),
    );
    assert!(matches!(heard(&server_rx), Heard::Request(..)));
    server.close();
    assert_eq!(heard(&client_rx), Heard::Exit(None));
    let result = answer.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(result, Err("Client stopped.".to_string()));
    assert!(client.is_closed());
    assert!(!client.request("late", json!({}), Box::new(|_| {})));
}

#[test]
fn a_dropped_end_reads_as_the_end_of_the_stream() {
    let (a, b) = pair();
    let (client, client_rx) = connect(a, "Client");
    drop(b);
    assert_eq!(heard(&client_rx), Heard::Exit(None));
    assert!(client.is_closed());
}

#[test]
fn a_line_split_over_writes_still_arrives_whole() {
    use std::io::Write;
    let (a, mut b) = pair();
    let (_client, client_rx) = connect(a, "Client");
    b.writer
        .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"x\",")
        .unwrap();
    b.writer.write_all(b"\"params\":{\"k\":1}}\n").unwrap();
    assert_eq!(heard(&client_rx), Heard::Note("x".into(), json!({"k": 1})));
}

#[test]
fn one_write_reads_back_over_several_small_reads_and_empty_ones_are_nothing() {
    use std::io::{Read, Write};
    let (mut a, mut b) = pair();
    assert_eq!(a.writer.write(b"").unwrap(), 0);
    a.writer.write_all(b"abcdefgh").unwrap();
    a.writer.write_all(b"ij").unwrap();
    drop(a.writer);
    assert_eq!(b.reader.read(&mut []).unwrap(), 0);
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut got = Vec::new();
        let mut buf = [0u8; 3];
        loop {
            let n = b.reader.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            got.extend_from_slice(&buf[..n]);
        }
        let _ = tx.send(got);
    });
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(10)).unwrap(),
        b"abcdefghij"
    );
}

#[test]
fn writing_to_a_dropped_reader_is_a_broken_pipe() {
    use std::io::Write;
    let (mut a, b) = pair();
    drop(b.reader);
    let err = a.writer.write_all(b"x").unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::BrokenPipe);
}

#[test]
fn a_write_that_fails_ends_the_connection_with_exit() {
    let (a, b) = pair();
    let (client, client_rx) = connect(a, "Client");
    drop(b.reader);
    assert!(!client.request("x", json!({}), Box::new(|_| {})));
    assert_eq!(heard(&client_rx), Heard::Exit(None));
    assert!(client.is_closed());
}

#[test]
fn a_read_waits_through_a_long_silence_for_the_next_write() {
    use std::io::{Read, Write};
    let (a, mut b) = pair();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut reader = a.reader;
        let mut buf = [0u8; 8];
        let got = reader.read(&mut buf).map(|n| buf[..n].to_vec());
        let _ = tx.send(got.map_err(|e| e.kind()));
    });
    assert_eq!(rx.recv_timeout(IDLE), Err(RecvTimeoutError::Timeout));
    b.writer.write_all(b"hi").unwrap();
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(10)).unwrap(),
        Ok(b"hi".to_vec())
    );
}

#[test]
fn a_line_sent_after_a_long_idle_pause_still_arrives() {
    let (client, client_rx, server, _server_rx) = rig();
    assert_eq!(client_rx.recv_timeout(IDLE), Err(RecvTimeoutError::Timeout));
    assert!(!client.is_closed());
    server.notify("late", json!({"n": 1}));
    assert_eq!(
        heard(&client_rx),
        Heard::Note("late".into(), json!({"n": 1}))
    );
}

#[test]
fn closing_a_reader_wakes_the_read_that_waits_and_breaks_the_peers_pipe() {
    use std::io::{Read, Write};
    let (a, mut b) = pair();
    let closer = a.reader.closer();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut reader = a.reader;
        let mut buf = [0u8; 8];
        let _ = tx.send(reader.read(&mut buf).map_err(|e| e.kind()));
    });
    assert_eq!(
        rx.recv_timeout(Duration::from_millis(100)),
        Err(RecvTimeoutError::Timeout)
    );
    closer.kill();
    assert_eq!(rx.recv_timeout(Duration::from_secs(10)).unwrap(), Ok(0));
    let err = b.writer.write_all(b"x").unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::BrokenPipe);
}

#[test]
fn after_the_closers_kill_a_read_returns_nothing_even_with_bytes_left_over() {
    use std::io::{Read, Write};
    let (mut a, mut b) = pair();
    let closer = b.reader.closer();
    a.writer.write_all(b"abcdef").unwrap();
    let mut buf = [0u8; 2];
    assert_eq!(b.reader.read(&mut buf).unwrap(), 2);
    assert_eq!(&buf, b"ab");
    closer.kill();
    assert_eq!(b.reader.read(&mut buf).unwrap(), 0);
}
