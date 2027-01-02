#![cfg(unix)]

use crate::client::{Client, ConnectOptions};
use crate::framing::{LineReader, MAX_LINE};
use crate::server::{Caller, Handler, Limits, OpSpec, Server, ServerConfig, ServerHandle};
use crate::testutil::TempDir;
use crate::tier::Allowlist;
use crate::wire::{ops, topics, ApiError, ClientKind};
use serde_json::{json, Map, Value};
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const FINISHED: usize = 5_000;
const WAIT: Duration = Duration::from_secs(30);
const OLD_HELLO: &str =
    r#"{"id":1,"op":"hello","args":{"client":"cli","version":"0.1.0","api":1}}"#;

pub(super) fn finished(n: usize) -> Value {
    let id = format!("0b9e1f3a-52c4-4d7e-9a61-{n:012}");
    let cwd = "/Users/example/src/acme/storefront/.claude/worktrees/checkout-form";
    json!({
        "id": id,
        "name": "Fix the checkout form when the address has two lines",
        "project": "storefront",
        "cwd": cwd,
        "group": "completed",
        "label": "Finished",
        "detail": null,
        "sinceMs": 1_790_000_000_000_i64 - (n as i64) * 60_000,
        "target": {"resume": {"session_id": id, "cwd": cwd}},
        "suggestedReply": null,
        "transcriptPath": format!("/Users/example/.claude/projects/-Users-example-src-acme-storefront/{id}.jsonl"),
        "host": "Terminal",
        "headless": false,
        "configDir": null,
        "command": null,
        "resumeSessionId": null,
    })
}

fn live(id: &str, group: &str, target: Value) -> Value {
    let mut row = finished(0);
    row["id"] = json!(id);
    row["group"] = json!(group);
    row["sinceMs"] = json!(1_000);
    row["target"] = target;
    row
}

fn live_rows() -> Vec<Value> {
    vec![
        live("asks", "needsInput", json!({"job": "asks"})),
        live("works", "working", json!({"process": 7})),
        live("rests", "completed", json!({"job": "rests"})),
    ]
}

pub(super) fn long_list() -> Value {
    let mut rows = live_rows();
    rows.extend((1..=FINISHED).map(finished));
    Value::Array(rows)
}

struct Lists(Mutex<Value>);

impl Handler for Lists {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        matches!(op, ops::SESSIONS_LIST | "big" | "echo").then_some(OpSpec::AGENT_READ)
    }

    fn call_with_extras(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
    ) -> (Result<Value, ApiError>, Map<String, Value>) {
        let mut extras = Map::new();
        if args.get("early").is_some() {
            extras.insert("partial".into(), json!(true));
        }
        (self.call(caller, op, args), extras)
    }

    fn call(&self, _: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            "big" => Ok(json!("x".repeat(MAX_LINE * 2))),
            "echo" => Ok(args.clone()),
            _ => Ok(self.0.lock().unwrap().clone()),
        }
    }

    fn topics(&self) -> &[&str] {
        &[topics::SESSIONS, topics::SESSIONS_OTHERS]
    }
}

pub(super) struct Running {
    _dir: TempDir,
    pub socket: PathBuf,
    pub handle: ServerHandle,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.handle.shutdown();
    }
}

pub(super) fn serve(list: Value) -> Running {
    let dir = TempDir::new("long");
    let socket = dir.path().join("run/notchlingd.sock");
    let server = Server::bind(
        ServerConfig {
            socket: socket.clone(),
            allowlist: Allowlist::empty(),
            events: None,
            version: "9.9.9".into(),
            limits: Limits::default(),
        },
        Arc::new(Lists(Mutex::new(list))),
    )
    .unwrap();
    let (handle, _thread) = server.spawn().unwrap();
    Running {
        _dir: dir,
        socket,
        handle,
    }
}

pub(super) fn ours(run: &Running) -> Client {
    let options = ConnectOptions {
        check_server: false,
        timeout: WAIT,
    };
    Client::connect_with(&run.socket, ClientKind::Cli, "0.1.0", &options).unwrap()
}

struct Raw {
    stream: UnixStream,
    reader: LineReader<UnixStream>,
}

impl Raw {
    fn hello(run: &Running, hello: &str) -> Raw {
        let mut raw = Raw::open(run);
        let reply = raw.ask(hello);
        assert_eq!(reply["ok"]["api"], 1, "{reply}");
        raw
    }

    fn open(run: &Running) -> Raw {
        let stream = UnixStream::connect(&run.socket).unwrap();
        stream.set_read_timeout(Some(WAIT)).unwrap();
        let reader = LineReader::with_max(stream.try_clone().unwrap(), MAX_LINE * 64);
        Raw { stream, reader }
    }

    fn line(&mut self) -> Vec<u8> {
        self.reader.next_line().unwrap().unwrap()
    }

    fn ask_line(&mut self, line: &str) -> Vec<u8> {
        self.stream.write_all(line.as_bytes()).unwrap();
        self.stream.write_all(b"\n").unwrap();
        self.line()
    }

    fn ask(&mut self, line: &str) -> Value {
        serde_json::from_slice(&self.ask_line(line)).unwrap()
    }

    fn follow(&mut self, topic: &str) {
        let ask = json!({"id": 2, "op": "events.subscribe", "args": {"topics": [topic]}});
        let reply = self.ask(&ask.to_string());
        assert!(reply.get("ok").is_some(), "{reply}");
    }
}

fn ids(list: &Value) -> Vec<&str> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap())
        .collect()
}

fn check_short(line: &[u8], list: &str) -> usize {
    assert!(line.len() <= MAX_LINE, "{} bytes", line.len());
    let line: Value = serde_json::from_slice(line).unwrap();
    assert!(line.get("err").is_none(), "{line}");
    let rows = &line[list];
    let got = ids(rows);
    assert_eq!(&got[..3], ["asks", "works", "rests"], "every live row");
    let kept = got.len() - 3;
    assert!((1_000..FINISHED).contains(&kept), "{kept}");
    let newest: Vec<Value> = (1..=kept).map(finished).collect();
    assert_eq!(rows.as_array().unwrap()[3..], newest[..], "the newest ones");
    assert_eq!(line["leftOut"], FINISHED - kept);
    let next = serde_json::to_vec(&finished(1)).unwrap().len() + 1;
    assert!(
        serde_json::to_vec(&line).unwrap().len() + next + 32 > MAX_LINE,
        "one more would not fit"
    );
    kept
}

#[test]
fn our_client_gets_every_row_of_a_long_list_by_reply_and_by_event() {
    let list = long_list();
    let run = serve(list.clone());
    let mut client = ours(&run);
    client.subscribe(&[topics::SESSIONS]).unwrap();
    let (got, extras) = client
        .call_with_extras(ops::SESSIONS_LIST, json!({"early": 1}))
        .unwrap();
    assert!(got == list, "the reply has every row");
    assert_eq!(Value::Object(extras), json!({"partial": true}));

    let sent = run
        .handle
        .publish(topics::SESSIONS, topics::SESSIONS_CHANGED, &list);
    assert_eq!(sent, 1);
    let event = client.next_event(WAIT).unwrap().unwrap();
    assert_eq!(event.event, topics::SESSIONS_CHANGED);
    assert!(event.data == list, "the event has every row");
    assert!(client.call(ops::SESSIONS_LIST, json!({})).unwrap() == list);
}

#[test]
fn a_client_with_the_old_hello_gets_the_live_rows_and_the_newest_finished_ones() {
    let list = long_list();
    let run = serve(list.clone());
    let mut old = Raw::hello(&run, OLD_HELLO);
    old.follow(topics::SESSIONS);
    let reply = old.ask_line(r#"{"id":3,"op":"sessions.list","args":{"early":1}}"#);
    check_short(&reply, "ok");
    let reply: Value = serde_json::from_slice(&reply).unwrap();
    assert_eq!((&reply["id"], &reply["partial"]), (&json!(3), &json!(true)));

    for _ in 0..2 {
        let sent = run
            .handle
            .publish(topics::SESSIONS, topics::SESSIONS_CHANGED, &list);
        assert_eq!(sent, 1);
        let event = old.line();
        check_short(&event, "data");
        let event: Value = serde_json::from_slice(&event).unwrap();
        assert_eq!(event["event"], topics::SESSIONS_CHANGED);
    }
    let echo = old.ask(r#"{"id":4,"op":"echo","args":{"still":"here"}}"#);
    assert_eq!(echo, json!({"id": 4, "ok": {"still": "here"}}));
}

#[test]
fn an_old_and_a_new_client_each_get_lines_of_their_own_length() {
    let list = long_list();
    let run = serve(list.clone());
    let mut new = ours(&run);
    let mut old = Raw::hello(&run, OLD_HELLO);
    let mut middle = Raw::hello(
        &run,
        r#"{"id":1,"op":"hello","args":{"client":"cli","version":"0.1.0","api":1,"maxLine":2000000}}"#,
    );
    new.subscribe(&[topics::SESSIONS]).unwrap();
    old.follow(topics::SESSIONS);
    middle.follow(topics::SESSIONS);
    let sent = run
        .handle
        .publish(topics::SESSIONS, topics::SESSIONS_CHANGED, &list);
    assert_eq!(sent, 3);
    let event = new.next_event(WAIT).unwrap().unwrap();
    assert!(event.data == list);
    let short = check_short(&old.line(), "data");
    let line = middle.line();
    assert!(line.len() <= 2_000_000, "{}", line.len());
    let more: Value = serde_json::from_slice(&line).unwrap();
    let kept = more["data"].as_array().unwrap().len() - 3;
    assert!(kept > short && kept < FINISHED, "{kept}");
    assert_eq!(more["leftOut"], FINISHED - kept);

    let ask = r#"{"id":5,"op":"sessions.list"}"#;
    assert_eq!(check_short(&old.ask_line(ask), "ok"), short);
    assert!(new.call(ops::SESSIONS_LIST, json!({})).unwrap() == list);
}

#[test]
fn a_list_over_the_longest_line_is_shortened_for_our_client_too() {
    let mut list = long_list();
    for row in list.as_array_mut().unwrap() {
        row["detail"] = json!("d".repeat(4_000));
    }
    let run = serve(list.clone());
    let mut client = ours(&run);
    client.subscribe(&[topics::SESSIONS]).unwrap();
    let (got, extras) = client
        .call_with_extras(ops::SESSIONS_LIST, json!({}))
        .unwrap();
    let kept = got.as_array().unwrap().len() - 3;
    assert!((3_000..FINISHED).contains(&kept), "{kept}");
    assert_eq!(extras["leftOut"], FINISHED - kept);
    assert_eq!(&ids(&got)[..3], ["asks", "works", "rests"]);
    run.handle
        .publish(topics::SESSIONS, topics::SESSIONS_CHANGED, &list);
    let event = client.next_event(WAIT).unwrap().unwrap();
    assert!(event.data.as_array().unwrap().len().abs_diff(kept + 3) <= 1);
}

#[test]
fn a_list_that_fits_is_sent_as_before() {
    let list = Value::Array(live_rows());
    let run = serve(list.clone());
    let mut old = Raw::hello(&run, OLD_HELLO);
    old.follow(topics::SESSIONS);
    let reply = old.ask(r#"{"id":3,"op":"sessions.list"}"#);
    assert_eq!(reply, json!({"id": 3, "ok": list}));
    run.handle
        .publish(topics::SESSIONS, topics::SESSIONS_CHANGED, &list);
    let event: Value = serde_json::from_slice(&old.line()).unwrap();
    assert_eq!(event, json!({"event": "sessions.changed", "data": list}));
}

#[test]
fn both_lists_of_the_other_tools_share_the_line() {
    let run = serve(json!([]));
    let mut old = Raw::hello(&run, OLD_HELLO);
    old.follow(topics::SESSIONS_OTHERS);
    let rows: Vec<Value> = (1..=FINISHED)
        .filter(|n| n % 100 != 0)
        .map(finished)
        .chain(live_rows())
        .collect();
    let delegated: Vec<Value> = (1..=FINISHED)
        .filter(|n| n % 100 == 0)
        .map(finished)
        .collect();
    let data = json!({"rows": rows, "delegated": delegated, "note": "kept"});
    run.handle
        .publish(topics::SESSIONS_OTHERS, topics::SESSIONS_OTHERS, &data);
    let line = old.line();
    assert!(line.len() <= MAX_LINE, "{}", line.len());
    let event: Value = serde_json::from_slice(&line).unwrap();
    assert_eq!(event["data"]["note"], "kept");
    let (some, few) = (
        ids(&event["data"]["rows"]),
        ids(&event["data"]["delegated"]),
    );
    assert_eq!(&some[some.len() - 3..], ["asks", "works", "rests"]);
    let kept = some.len() - 3 + few.len();
    assert_eq!(few.len(), kept / 100, "the newest over both lists");
    assert_eq!(event["leftOut"], FINISHED - kept);
}

#[test]
fn only_a_session_list_is_shortened_and_another_long_reply_needs_a_long_line() {
    let run = serve(json!([]));
    let ask = r#"{"id":6,"op":"big"}"#;
    let reply = Raw::hello(&run, OLD_HELLO).ask(ask);
    assert_eq!(reply["err"]["code"], "internal");
    let big = ours(&run).call("big", json!({})).unwrap();
    assert_eq!(big.as_str().unwrap().len(), MAX_LINE * 2);
}

#[test]
fn a_request_may_still_hold_one_mebibyte() {
    let run = serve(json!([]));
    let mut client = ours(&run);
    let long = json!({"text": "x".repeat(MAX_LINE)});
    assert!(client.call("echo", long.clone()).is_err());
    let mut raw = Raw::hello(
        &run,
        r#"{"id":1,"op":"hello","args":{"client":"cli","version":"0.1.0","api":1,"maxLine":16777216}}"#,
    );
    let ask = json!({"id": 2, "op": "echo", "args": long}).to_string();
    let _ = raw.stream.write_all(ask.as_bytes());
    let _ = raw.stream.write_all(b"\n");
    assert!(!matches!(raw.reader.next_line(), Ok(Some(_))));
}

#[test]
fn a_line_length_no_reply_fits_is_refused() {
    let run = serve(json!([]));
    for said in ["0", "4095", "-1", "\"long\""] {
        let hello = format!(
            r#"{{"id":1,"op":"hello","args":{{"client":"cli","version":"0.1.0","api":1,"maxLine":{said}}}}}"#
        );
        let reply = Raw::open(&run).ask(&hello);
        assert_eq!(reply["err"]["code"], "bad_request", "{said}: {reply}");
    }
}

#[test]
fn a_change_nobody_follows_is_sent_to_nobody() {
    let run = serve(json!([]));
    let _idle = ours(&run);
    let sent = run
        .handle
        .publish(topics::SESSIONS, topics::SESSIONS_CHANGED, &long_list());
    assert_eq!(sent, 0);
}

#[test]
#[ignore = "a measurement: one change of 5,000 rows with six subscribers; run it by hand in release"]
fn one_change_with_six_subscribers() {
    let list = long_list();
    let bytes = serde_json::to_vec(&list).unwrap().len();
    for old_ones in [0, 3] {
        let run = serve(list.clone());
        let mut new: Vec<Client> = (old_ones..6).map(|_| ours(&run)).collect();
        let mut old: Vec<Raw> = (0..old_ones).map(|_| Raw::hello(&run, OLD_HELLO)).collect();
        new.iter_mut()
            .for_each(|c| c.subscribe(&[topics::SESSIONS]).unwrap());
        old.iter_mut().for_each(|c| c.follow(topics::SESSIONS));
        let mut took = Vec::new();
        for _ in 0..20 {
            let began = Instant::now();
            let sent = run
                .handle
                .publish(topics::SESSIONS, topics::SESSIONS_CHANGED, &list);
            took.push(began.elapsed());
            assert_eq!(sent, 6);
            for client in &mut new {
                let event = client.next_event(WAIT).unwrap().unwrap();
                assert_eq!(event.data.as_array().unwrap().len(), FINISHED + 3);
            }
            old.iter_mut()
                .for_each(|c| assert!(c.line().len() <= MAX_LINE));
        }
        took.sort();
        println!(
            "list {bytes} bytes; {old_ones} old of 6; publish median {:?}, worst {:?}",
            took[took.len() / 2],
            took[took.len() - 1]
        );
    }
}
