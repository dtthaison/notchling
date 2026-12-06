use super::*;
use crate::tools::acp::{Connection, Handler};
use serde_json::{json, Value};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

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
    let mut got = Vec::new();
    let mut buf = [0u8; 3];
    loop {
        let n = b.reader.read(&mut buf).unwrap();
        if n == 0 {
            break;
        }
        got.extend_from_slice(&buf[..n]);
    }
    assert_eq!(got, b"abcdefghij");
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
fn closing_while_another_thread_writes_still_closes_the_pipe() {
    use std::io::Read;
    let (a, b) = pair();
    let mut peer = b;
    let client = Connection::over(a.reader, a.writer, "Client");
    let (tx, rx) = channel();
    client.start(Arc::new(Recorder(Mutex::new(tx))));
    let writers: Vec<_> = (0..4)
        .map(|_| {
            let c = client.clone();
            std::thread::spawn(move || {
                for _ in 0..500 {
                    c.notify("n", json!({"pad": "x".repeat(64)}));
                }
            })
        })
        .collect();
    std::thread::sleep(Duration::from_millis(5));
    client.close();
    for w in writers {
        w.join().unwrap();
    }
    drop(rx);
    let (done_tx, done) = channel();
    std::thread::spawn(move || {
        let mut sink = Vec::new();
        let _ = peer.reader.read_to_end(&mut sink);
        let _ = done_tx.send(());
    });
    done.recv_timeout(Duration::from_secs(10))
        .expect("the peer sees the end of the stream");
}

struct Watch<T>(T, Sender<&'static str>, &'static str);

impl<T> Drop for Watch<T> {
    fn drop(&mut self) {
        let _ = self.1.send(self.2);
    }
}

impl<T: std::io::Read> std::io::Read for Watch<T> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buf)
    }
}

struct Stuck {
    gate: Receiver<()>,
    seen: Sender<&'static str>,
}

impl std::io::Write for Stuck {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        let _ = self.seen.send("writing");
        let _ = self.gate.recv_timeout(Duration::from_secs(10));
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Drop for Stuck {
    fn drop(&mut self) {
        let _ = self.seen.send("writer dropped");
    }
}

fn next(rx: &Receiver<&'static str>) -> &'static str {
    rx.recv_timeout(Duration::from_secs(10)).expect("an event")
}

#[test]
fn a_connection_dropped_before_start_frees_its_reader_while_the_peer_stays_silent() {
    let (a, b) = pair();
    let (tx, rx) = channel();
    let client = Connection::over(Watch(a.reader, tx, "reader dropped"), a.writer, "Client");
    drop(client);
    assert_eq!(next(&rx), "reader dropped");
    drop(b);
}

#[test]
fn closing_a_started_connection_frees_its_reader_while_the_peer_stays_silent() {
    let (a, b) = pair();
    let (tx, rx) = channel();
    let client = Connection::over(Watch(a.reader, tx, "reader dropped"), a.writer, "Client");
    let (htx, _hrx) = channel();
    client.start(Arc::new(Recorder(Mutex::new(htx))));
    client.close();
    assert_eq!(next(&rx), "reader dropped");
    drop(b);
}

#[test]
fn dropping_a_connection_closes_its_writer() {
    let (tx, rx) = channel();
    let (gate_tx, gate) = channel();
    let (a, b) = pair();
    let client = Connection::over(a.reader, Stuck { gate, seen: tx }, "Client");
    drop(gate_tx);
    drop(b);
    drop(client);
    assert_eq!(next(&rx), "writer dropped");
}

#[test]
fn closing_while_a_write_is_in_flight_drops_the_writer_when_the_write_returns() {
    let (tx, rx) = channel();
    let (gate_tx, gate) = channel();
    let (a, _b) = pair();
    let client = Connection::over(a.reader, Stuck { gate, seen: tx }, "Client");
    let writer = {
        let c = client.clone();
        std::thread::spawn(move || c.notify("n", json!({})))
    };
    assert_eq!(next(&rx), "writing");
    client.close();
    gate_tx.send(()).unwrap();
    writer.join().unwrap();
    assert_eq!(next(&rx), "writer dropped");
    assert!(client.is_closed());
}
