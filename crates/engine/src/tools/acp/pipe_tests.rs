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
